import { useT } from "../../lib/i18n";
import { linkSimkl, SimklReadOnly, startDeviceSignIn, waitForDeviceSignIn, type DeviceCode } from "../../lib/simkl";
import { DeviceCodeSignIn, type SignInEnd } from "./DeviceCodeSignIn";

type Why = "expired" | "refused" | "readOnly";

export function SimklSignIn({ space }: { space: string | null }) {
  const t = useT();
  const finish = async (code: DeviceCode, signal: AbortSignal, linking: () => void): Promise<SignInEnd<Why>> => {
    const result = await waitForDeviceSignIn(code, { signal });
    if (result.state !== "allowed") return { linked: false, why: result.state === "expired" ? "expired" : "refused" };
    linking();
    try {
      await linkSimkl(space, result.tokens);
    } catch (e) {
      if (e instanceof SimklReadOnly) return { linked: false, why: "readOnly" };
      throw e;
    }
    return { linked: true };
  };
  return (
    <DeviceCodeSignIn
      service={t("settings.services.simkl.title")}
      intro={t("settings.services.simkl.intro")}
      start={() => startDeviceSignIn().then((code) => ({ ...code, openUrl: code.completeUrl }))}
      finish={finish}
      why={{
        expired: t("settings.services.simkl.expired"),
        refused: t("settings.services.simkl.refused"),
        readOnly: t("settings.services.simkl.readOnly"),
      }}
    />
  );
}
