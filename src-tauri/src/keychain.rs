//! The sign-in session, API keys and add-on links in the system's keychain: Keychain on macOS,
//! Credential Manager on Windows, the Secret Service on Linux, and values sealed with an Android
//! Keystore key on Android (`PolarKeys.kt`). The web view's auth client stores its session through
//! these commands (src/lib/platform/keychain.ts); where there is no keychain, or it refuses, the
//! commands fail and the web view keeps the session itself, as before; settings sync keeps its copy
//! of the keys the same way (`polar.sync.<profile>`). Keys and links are managed through
//! [`polar_app::AppCore`]'s vault ([`secret_store`]); the web view can't read them here.
//!
//! How a value is split to fit is `polar_library::keychain`; this file only talks to the
//! `keyring` crate on desktops and to `PolarKeys` over JNI on Android.

#[cfg(not(target_os = "android"))]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use polar_app::platform::ArcSecretStore;
use polar_library::keychain::{Chunked, SecretStore, StoreError};
use polar_library::vault::Place;
use tauri::State;

use crate::commands::{CmdError, Result};
use crate::AppState;

/// The service every entry is filed under: the app id, so it stays when the name changes,
/// and a dev build's are its own.
#[cfg(not(target_os = "android"))]
const SERVICE: &str = crate::dev_channel::IDENTIFIER;

/// What the web view may keep here: the auth client's own keys, settings sync's copy of the
/// keys and passphrase (src/lib/account/localSecrets.ts), the sign-ins of linked list services per
/// profile (`polar.link.<service>.<profile>`, src/lib/lists/linkStore.ts) and a dev build's
/// database connection (`polar.devdb`, src/lib/account/devDatabase.ts), nothing else; never
/// [`vault::NAME`].
fn allowed(name: &str) -> bool {
    (name.starts_with("polar.auth")
        || name.starts_with("polar.sync.")
        || name.starts_with("polar.link.")
        || name == "polar.devdb")
        && name.len() <= 64
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_')
}

/// Windows refuses a credential over 2,560 bytes; the others take far more than a session.
#[cfg(windows)]
const MAX_ENTRY: usize = 2048;
#[cfg(not(windows))]
const MAX_ENTRY: usize = 1 << 20;

/// One at a time: a split value is several entries, and two writes must not interleave.
static LOCK: Mutex<()> = Mutex::new(());

pub struct System;

/// Once the OS keychain is known to be unavailable or denied for this process run, stop asking it
/// so concurrent or follow-up reads never queue up a loop of system password modals.
#[cfg(not(target_os = "android"))]
static UNAVAILABLE: AtomicBool = AtomicBool::new(false);

/// Ad-hoc signed macOS builds change CDHash on every install/update, causing macOS's legacy login
/// keychain to pop up a blocking password prompt on every item. Skip the keychain until the build
/// carries a stable signing identity (Developer ID / Apple Development with a team identifier).
#[cfg(target_os = "macos")]
fn macos_keychain_allowed() -> bool {
    use std::sync::OnceLock;
    extern "C" {
        fn polar_macos_has_stable_signature() -> std::ffi::c_int;
    }
    static ALLOWED: OnceLock<bool> = OnceLock::new();
    *ALLOWED.get_or_init(|| {
        let ok = unsafe { polar_macos_has_stable_signature() } != 0;
        if !ok {
            tracing::info!("macOS build is ad-hoc signed: keeping secrets in local storage instead of login Keychain");
        }
        ok
    })
}

#[cfg(not(target_os = "android"))]
impl System {
    fn check_available() -> std::result::Result<(), StoreError> {
        if UNAVAILABLE.load(Ordering::Relaxed) {
            return Err(StoreError::Unavailable("keychain unavailable for this run".into()));
        }
        #[cfg(target_os = "macos")]
        if !macos_keychain_allowed() {
            UNAVAILABLE.store(true, Ordering::Relaxed);
            return Err(StoreError::Unavailable("macOS build is ad-hoc signed".into()));
        }
        Ok(())
    }

    fn entry(name: &str) -> std::result::Result<keyring::Entry, StoreError> {
        Self::check_available()?;
        keyring::Entry::new(SERVICE, name).map_err(to_store_error)
    }
}

#[cfg(not(target_os = "android"))]
fn to_store_error(e: keyring::Error) -> StoreError {
    use keyring::Error;
    let err = match e {
        Error::NoDefaultStore | Error::NotSupportedByStore(_) | Error::NoStorageAccess(_) => {
            StoreError::Unavailable(e.to_string())
        }
        // Linux without a running Secret Service (or macOS user clicking Deny / Cancel) fails here.
        Error::PlatformFailure(_) => StoreError::Unavailable(e.to_string()),
        other => StoreError::Failed(other.to_string()),
    };
    if matches!(err, StoreError::Unavailable(_)) {
        UNAVAILABLE.store(true, Ordering::Relaxed);
    }
    err
}

#[cfg(not(target_os = "android"))]
impl SecretStore for System {
    fn get(&self, name: &str) -> std::result::Result<Option<Vec<u8>>, StoreError> {
        match Self::entry(name)?.get_secret() {
            Ok(bytes) => Ok(Some(bytes)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(to_store_error(e)),
        }
    }
    fn set(&self, name: &str, value: &[u8]) -> std::result::Result<(), StoreError> {
        Self::entry(name)?.set_secret(value).map_err(to_store_error)
    }
    fn delete(&self, name: &str) -> std::result::Result<(), StoreError> {
        match Self::entry(name)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(to_store_error(e)),
        }
    }
}

#[cfg(target_os = "android")]
mod android {
    use std::sync::OnceLock;

    use jni::objects::{GlobalRef, JByteArray, JClass, JObject, JValue};
    use jni::JNIEnv;
    use polar_library::keychain::{SecretStore, StoreError};

    static POLAR_KEYS_CLASS: OnceLock<Option<GlobalRef>> = OnceLock::new();

    /// Calls `PolarKeys.<method>(context, name, …)` (PolarKeys.kt) on this thread, attached to
    /// the app's VM for the call. The class comes from the app's class loader (cached in a
    /// `GlobalRef` once loaded): a thread Rust started can't find it by name. An exception reads
    /// as a failure, with no detail: it may name the value's file.
    fn call<T>(
        f: impl for<'l> FnOnce(&mut JNIEnv<'l>, &JClass<'l>, &JObject<'l>) -> jni::errors::Result<T>,
    ) -> Result<T, StoreError> {
        let ctx = ndk_context::android_context();
        // SAFETY: the VM and the activity Tauri recorded in ndk_context live as long as the app.
        let vm =
            unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| StoreError::Unavailable(e.to_string()))?;
        let mut env = vm.attach_current_thread().map_err(|e| StoreError::Unavailable(e.to_string()))?;
        let found = env.with_local_frame(16, |env| -> jni::errors::Result<std::result::Result<T, bool>> {
            let context = unsafe { JObject::from_raw(ctx.context().cast()) };
            let class_ref = if let Some(cached) = POLAR_KEYS_CLASS.get() {
                cached.as_ref()
            } else {
                let loader = env.call_method(&context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?.l()?;
                let class_name = env.new_string("app.getpolar.desktop.PolarKeys")?;
                let loaded = match env.call_method(
                    &loader,
                    "loadClass",
                    "(Ljava/lang/String;)Ljava/lang/Class;",
                    &[JValue::Object(&class_name)],
                ) {
                    Ok(c) => Some(env.new_global_ref(c.l()?)?),
                    Err(jni::errors::Error::JavaException) => {
                        let _ = env.exception_clear();
                        None
                    }
                    Err(e) => return Err(e),
                };
                let _ = POLAR_KEYS_CLASS.set(loaded);
                POLAR_KEYS_CLASS.get().and_then(|c| c.as_ref())
            };
            let Some(class_ref) = class_ref else {
                return Ok(Err(false));
            };
            let class = JClass::from(env.new_local_ref(class_ref.as_obj())?);
            match f(env, &class, &context) {
                Ok(v) => Ok(Ok(v)),
                Err(jni::errors::Error::JavaException) => Ok(Err(true)),
                Err(e) => Err(e),
            }
        });
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
        match found {
            Ok(Ok(v)) => Ok(v),
            // An APK without PolarKeys: no keychain, as before it.
            Ok(Err(false)) => Err(StoreError::Unavailable("no keychain in this build".into())),
            Ok(Err(true)) => Err(StoreError::Failed("the Android keystore refused".into())),
            Err(e) => Err(StoreError::Failed(e.to_string())),
        }
    }

    impl SecretStore for super::System {
        fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
            call(|env, class, context| {
                let name = env.new_string(name)?;
                let sig = "(Landroid/content/Context;Ljava/lang/String;)[B";
                let got = env
                    .call_static_method(class, "get", sig, &[JValue::Object(context), JValue::Object(&name)])?
                    .l()?;
                if got.is_null() {
                    return Ok(None);
                }
                env.convert_byte_array(JByteArray::from(got)).map(Some)
            })
        }
        fn set(&self, name: &str, value: &[u8]) -> Result<(), StoreError> {
            call(|env, class, context| {
                let name = env.new_string(name)?;
                let bytes = env.byte_array_from_slice(value)?;
                let sig = "(Landroid/content/Context;Ljava/lang/String;[B)V";
                let args = [JValue::Object(context), JValue::Object(&name), JValue::Object(&bytes)];
                env.call_static_method(class, "set", sig, &args).map(drop)
            })
        }
        fn delete(&self, name: &str) -> Result<(), StoreError> {
            call(|env, class, context| {
                let name = env.new_string(name)?;
                let sig = "(Landroid/content/Context;Ljava/lang/String;)V";
                env.call_static_method(class, "delete", sig, &[JValue::Object(context), JValue::Object(&name)])
                    .map(drop)
            })
        }
    }
}

/// Serialized [`SecretStore`] adapter injected into [`polar_app::AppCore`] so `AppCore`'s vault
/// and Tauri's `keychain_*` commands share [`LOCK`] and never interleave OS keychain operations.
struct TauriSecretStore;

impl SecretStore for TauriSecretStore {
    fn get(&self, name: &str) -> std::result::Result<Option<Vec<u8>>, StoreError> {
        let _one = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        System.get(name)
    }

    fn set(&self, name: &str, value: &[u8]) -> std::result::Result<(), StoreError> {
        let _one = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        System.set(name, value)
    }

    fn delete(&self, name: &str) -> std::result::Result<(), StoreError> {
        let _one = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        System.delete(name)
    }
}

/// Returns the platform keychain store for [`polar_app::AppCore`].
pub fn secret_store() -> ArcSecretStore {
    ArcSecretStore::new(Arc::new(TauriSecretStore))
}

/// Where this device keeps its keys and add-on links: `keychain`, `file` or `unreadable`.
#[tauri::command]
pub fn secrets_place(state: State<'_, AppState>) -> Place {
    state.core().secrets_place()
}

/// Runs `f` on the keychain off the async runtime: a keychain call can wait on a prompt or D-Bus.
async fn with_keychain<T: Send + 'static>(
    name: String,
    f: impl FnOnce(&Chunked<System>, &str) -> std::result::Result<T, StoreError> + Send + 'static,
) -> Result<T> {
    if !allowed(&name) {
        return Err(CmdError::Unsupported("not a name kept in the keychain".into()));
    }
    let done = tauri::async_runtime::spawn_blocking(move || {
        let _one = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        f(&Chunked::new(System, MAX_ENTRY), &name)
    })
    .await
    .map_err(|e| CmdError::Other(e.to_string()))?;
    done.map_err(|e| {
        // Says which kind of failure, never the value.
        tracing::warn!("{e}");
        match e {
            StoreError::Unavailable(why) => CmdError::Unsupported(why),
            StoreError::Failed(why) => CmdError::Other(why),
        }
    })
}

/// The value under `name`, or null when there is none.
#[tauri::command]
pub async fn keychain_get(name: String) -> Result<Option<String>> {
    // A value that isn't text wasn't written by the auth client: none.
    with_keychain(name, |keys, name| Ok(keys.get(name)?.and_then(|bytes| String::from_utf8(bytes).ok()))).await
}

#[tauri::command]
pub async fn keychain_set(name: String, value: String) -> Result<()> {
    with_keychain(name, move |keys, name| keys.set(name, value.as_bytes())).await
}

#[tauri::command]
pub async fn keychain_delete(name: String) -> Result<()> {
    with_keychain(name, |keys, name| keys.delete(name)).await
}

#[cfg(test)]
mod tests {
    use super::allowed;

    #[test]
    fn only_the_web_views_own_names() {
        assert!(allowed("polar.auth"));
        assert!(allowed("polar.auth-code-verifier"));
        assert!(allowed("polar.auth-user"));
        assert!(!allowed("polar.settings"));
        assert!(!allowed(polar_library::vault::NAME));
        assert!(allowed("polar.sync.local"));
        assert!(allowed("polar.sync.00000000-0000-4000-8000-000000000000"));
        assert!(!allowed("polar.syncx"));
        assert!(allowed("polar.devdb"));
        assert!(!allowed("polar.devdbx"));
        assert!(allowed("polar.link.anilist.00000000-0000-4000-8000-000000000000"));
        assert!(allowed("polar.link.anilist.local"));
        assert!(!allowed("polar.linkx"));
        assert!(!allowed("tmdb"));
        assert!(!allowed("polar.auth\u{0}x"));
        assert!(!allowed("polar.auth/../x"));
        assert!(!allowed(&format!("polar.auth{}", "x".repeat(60))));
    }
}
