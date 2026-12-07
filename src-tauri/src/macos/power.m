// Keep a Mac's display from dimming, triggering the screen saver, or sleeping while a video plays
// (src-tauri/src/keep_awake.rs).
//
// mpv only stops the screensaver from its own windows: drawing through the render API
// (`vo=libmpv`, macos/mpv_view.m) it leaves that to the app. Holding only NSProcessInfo's
// NSActivityIdleDisplaySleepDisabled is not enough on modern macOS (especially MacBooks on battery
// with short display-sleep / half-dim / screen saver timers): it never creates or refreshes
// `UserIsActive`, cannot brighten an already-dimmed display, and leaves the user-idle timer expired
// if briefly released between episodes.
//
// While any source bit is active (bit 0 = frontend UI, bit 1 = native libmpv playback), we hold:
//   1. Direct IOKit `kIOPMAssertionTypePreventUserIdleDisplaySleep` (`IOPMAssertionCreateWithName`),
//   2. `NSProcessInfo` `NSActivityIdleDisplaySleepDisabled | NSActivityUserInitiated` (prevents App Nap),
//   3. `IOPMAssertionDeclareUserActivity` (`kIOPMUserActiveLocal`) on activation (un-dims a dimmed
//      display and sets `UserIsActive`) and refreshed every 30 s while the screen is awake/unlocked.
//
// Workspace sleep/screen-sleep/session-resign and screen-lock notifications release all display
// assertions and pause the `DeclareUserActivity` heartbeat so a manually locked, switched-away, or
// sleeping Mac can sleep normally and is never woken; wake/unlock re-acquires them if still active.

#import <Cocoa/Cocoa.h>
#import <IOKit/pwr_mgt/IOPMLib.h>
#include <stdbool.h>
#include <stdint.h>
#include <unistd.h>

static CFStringRef const kPolarPowerReason = CFSTR("Polarity video playback");
static NSString *const kPolarPowerReasonNS = @"Polarity video playback";
static const uint64_t kHeartbeatIntervalNs = 30ULL * NSEC_PER_SEC;
static const uint64_t kHeartbeatLeewayNs = 2ULL * NSEC_PER_SEC;

// Guarded exclusively by `power_queue()`.
static uint32_t active_sources = 0;
static IOPMAssertionID display_assertion = kIOPMNullAssertionID;
static IOPMAssertionID user_activity_assertion = kIOPMNullAssertionID;
static id<NSObject> process_activity = nil;
static dispatch_source_t heartbeat_timer = nil;
static BOOL screen_asleep = NO;
static BOOL system_sleeping = NO;
static BOOL screen_locked = NO;
static BOOL session_inactive = NO;

// Main-thread observer tokens (retained for process lifetime once installed).
static NSMutableArray<id<NSObject>> *workspace_observers = nil;
static NSMutableArray<id<NSObject>> *distributed_observers = nil;

static dispatch_queue_t power_queue(void) {
    static dispatch_queue_t queue = nil;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        queue = dispatch_queue_create("app.getpolar.keep_awake", DISPATCH_QUEUE_SERIAL);
    });
    return queue;
}

static BOOL can_declare_user_activity_locked(void) {
    return active_sources != 0 && !screen_asleep && !system_sleeping && !screen_locked && !session_inactive;
}

static void stop_heartbeat_locked(void) {
    if (heartbeat_timer) {
        dispatch_source_cancel(heartbeat_timer);
        heartbeat_timer = nil;
    }
}

static void release_user_activity_locked(void) {
    if (user_activity_assertion != kIOPMNullAssertionID) {
        IOReturn r = IOPMAssertionRelease(user_activity_assertion);
        if (r != kIOReturnSuccess) {
            NSLog(@"polar: IOPMAssertionRelease(userActivity) failed: 0x%x", r);
        }
        user_activity_assertion = kIOPMNullAssertionID;
    }
}

static void ensure_display_assertions_locked(void) {
    if (display_assertion == kIOPMNullAssertionID) {
        IOPMAssertionID aid = kIOPMNullAssertionID;
        IOReturn r = IOPMAssertionCreateWithName(
            kIOPMAssertionTypePreventUserIdleDisplaySleep,
            kIOPMAssertionLevelOn,
            kPolarPowerReason,
            &aid);
        if (r == kIOReturnSuccess) {
            display_assertion = aid;
        } else {
            NSLog(@"polar: IOPMAssertionCreateWithName(PreventUserIdleDisplaySleep) failed: 0x%x", r);
        }
    }
    if (!process_activity) {
        process_activity = [NSProcessInfo.processInfo
            beginActivityWithOptions:NSActivityIdleDisplaySleepDisabled | NSActivityUserInitiated
                              reason:kPolarPowerReasonNS];
        if (!process_activity) {
            NSLog(@"polar: NSProcessInfo beginActivityWithOptions returned nil");
        }
    }
}

static void declare_user_activity_locked(void) {
    if (!can_declare_user_activity_locked()) return;
    IOReturn r = IOPMAssertionDeclareUserActivity(kPolarPowerReason, kIOPMUserActiveLocal, &user_activity_assertion);
    if (r != kIOReturnSuccess) {
        NSLog(@"polar: IOPMAssertionDeclareUserActivity failed: 0x%x", r);
    }
}

static void start_heartbeat_locked(void) {
    if (heartbeat_timer || !can_declare_user_activity_locked()) return;
    dispatch_source_t timer = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, power_queue());
    if (!timer) {
        NSLog(@"polar: failed to create keep-awake heartbeat timer");
        return;
    }
    dispatch_source_set_timer(
        timer,
        dispatch_time(DISPATCH_TIME_NOW, (int64_t)kHeartbeatIntervalNs),
        kHeartbeatIntervalNs,
        kHeartbeatLeewayNs);
    dispatch_source_set_event_handler(timer, ^{
        if (!can_declare_user_activity_locked()) {
            stop_heartbeat_locked();
            return;
        }
        ensure_display_assertions_locked();
        declare_user_activity_locked();
    });
    heartbeat_timer = timer;
    dispatch_resume(timer);
}

static void release_all_assertions_locked(void) {
    stop_heartbeat_locked();
    if (process_activity) {
        [NSProcessInfo.processInfo endActivity:process_activity];
        process_activity = nil;
    }
    if (display_assertion != kIOPMNullAssertionID) {
        IOReturn r = IOPMAssertionRelease(display_assertion);
        if (r != kIOReturnSuccess) {
            NSLog(@"polar: IOPMAssertionRelease(PreventUserIdleDisplaySleep) failed: 0x%x", r);
        }
        display_assertion = kIOPMNullAssertionID;
    }
    release_user_activity_locked();
}

static void apply_state_locked(uint32_t prev_sources) {
    if (can_declare_user_activity_locked()) {
        ensure_display_assertions_locked();
        if (prev_sources == 0 || user_activity_assertion == kIOPMNullAssertionID) {
            declare_user_activity_locked();
        }
        start_heartbeat_locked();
    } else {
        release_all_assertions_locked();
    }
}

static void on_suspend_signal(void (^update_flag)(void)) {
    dispatch_async(power_queue(), ^{
        update_flag();
        release_all_assertions_locked();
    });
}

static void on_resume_signal(void (^update_flag)(void)) {
    dispatch_async(power_queue(), ^{
        update_flag();
        if (can_declare_user_activity_locked()) {
            ensure_display_assertions_locked();
            declare_user_activity_locked();
            start_heartbeat_locked();
        }
    });
}

static void install_observers_once(void) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        dispatch_async(dispatch_get_main_queue(), ^{
            // Only attach AppKit workspace observers inside a real GUI app (skip in headless tests).
            if (!NSApp) return;
            workspace_observers = [NSMutableArray array];
            distributed_observers = [NSMutableArray array];

            NSNotificationCenter *ws = NSWorkspace.sharedWorkspace.notificationCenter;
            NSOperationQueue *main = NSOperationQueue.mainQueue;

            [workspace_observers addObject:[ws addObserverForName:NSWorkspaceWillSleepNotification
                                                           object:nil
                                                            queue:main
                                                       usingBlock:^(NSNotification *note) {
                                                           (void)note;
                                                           on_suspend_signal(^{ system_sleeping = YES; });
                                                       }]];
            [workspace_observers addObject:[ws addObserverForName:NSWorkspaceDidWakeNotification
                                                           object:nil
                                                            queue:main
                                                       usingBlock:^(NSNotification *note) {
                                                           (void)note;
                                                           on_resume_signal(^{ system_sleeping = NO; });
                                                       }]];
            [workspace_observers addObject:[ws addObserverForName:NSWorkspaceScreensDidSleepNotification
                                                           object:nil
                                                            queue:main
                                                       usingBlock:^(NSNotification *note) {
                                                           (void)note;
                                                           on_suspend_signal(^{ screen_asleep = YES; });
                                                       }]];
            [workspace_observers addObject:[ws addObserverForName:NSWorkspaceScreensDidWakeNotification
                                                           object:nil
                                                            queue:main
                                                       usingBlock:^(NSNotification *note) {
                                                           (void)note;
                                                           on_resume_signal(^{ screen_asleep = NO; });
                                                       }]];
            [workspace_observers addObject:[ws addObserverForName:NSWorkspaceSessionDidResignActiveNotification
                                                           object:nil
                                                            queue:main
                                                       usingBlock:^(NSNotification *note) {
                                                           (void)note;
                                                           on_suspend_signal(^{ session_inactive = YES; });
                                                       }]];
            [workspace_observers addObject:[ws addObserverForName:NSWorkspaceSessionDidBecomeActiveNotification
                                                           object:nil
                                                            queue:main
                                                       usingBlock:^(NSNotification *note) {
                                                           (void)note;
                                                           on_resume_signal(^{ session_inactive = NO; });
                                                       }]];

            NSDistributedNotificationCenter *dist = NSDistributedNotificationCenter.defaultCenter;
            [distributed_observers addObject:[dist addObserverForName:@"com.apple.screenIsLocked"
                                                               object:nil
                                                                queue:main
                                                           usingBlock:^(NSNotification *note) {
                                                               (void)note;
                                                               on_suspend_signal(^{ screen_locked = YES; });
                                                           }]];
            [distributed_observers addObject:[dist addObserverForName:@"com.apple.screenIsUnlocked"
                                                               object:nil
                                                                queue:main
                                                           usingBlock:^(NSNotification *note) {
                                                               (void)note;
                                                               on_resume_signal(^{ screen_locked = NO; });
                                                           }]];
        });
    });
}

/// Enable or disable an independent keep-awake source bit (`source` 0..31). Safe from any thread;
/// executes synchronously on the dedicated power queue so state changes take effect immediately.
void polar_macos_set_keep_awake_source(uint32_t source, bool on) {
    if (source >= 32) return;
    uint32_t bit = 1u << source;
    install_observers_once();
    dispatch_sync(power_queue(), ^{
        uint32_t prev = active_sources;
        if (on) active_sources |= bit;
        else active_sources &= ~bit;
        apply_state_locked(prev);
    });
}

/// Release every keep-awake source and assertion immediately (e.g. app exit). Safe from any thread.
void polar_macos_clear_keep_awake(void) {
    dispatch_sync(power_queue(), ^{
        uint32_t prev = active_sources;
        active_sources = 0;
        apply_state_locked(prev);
    });
}

/// Diagnostic/test helper: counts active IOKit power assertions owned by this PID whose `AssertType`
/// equals `type_utf8` (or total assertions for this PID when `type_utf8` is NULL). Returns -1 on error.
int polar_macos_count_own_assertions(const char *type_utf8) {
    @autoreleasepool {
        CFDictionaryRef all = NULL;
        if (IOPMCopyAssertionsByProcess(&all) != kIOReturnSuccess || !all) {
            return -1;
        }
        NSDictionary *dict = (__bridge_transfer NSDictionary *)all;
        NSArray *mine = dict[@(getpid())];
        if (!mine) return 0;
        if (!type_utf8) return (int)mine.count;
        NSString *wanted = [NSString stringWithUTF8String:type_utf8];
        if (!wanted) return -1;
        int count = 0;
        for (NSDictionary *entry in mine) {
            if ([entry[@"AssertType"] isEqualToString:wanted]) {
                count++;
            }
        }
        return count;
    }
}
