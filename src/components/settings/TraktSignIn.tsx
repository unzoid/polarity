import { useT } from "../../lib/i18n";
import { linkTrakt, startDeviceSignIn, waitForDeviceSignIn, type DeviceCode } from "../../lib/trakt";
import { DeviceCodeSignIn, type SignInEnd } from "./DeviceCodeSignIn";

type Why = "denied" | "expired" | "refused";

export function TraktSignIn({ space }: { space: string | null }) {
  const t = useT();
  const finish = async (code: DeviceCode, signal: AbortSignal, linking: () => void): Promise<SignInEnd<Why>> => {
    const result = await waitForDeviceSignIn(code, { signal });
    if (result.state !== "allowed") return { linked: false, why: result.state === "denied" ? "denied" : result.state === "expired" ? "expired" : "refused" };
    linking();
    await linkTrakt(space, result.tokens);
    return { linked: true };
  };
  return (
    <DeviceCodeSignIn
      service={t("settings.services.trakt.title")}
      intro={t("settings.services.trakt.intro")}
      start={() => startDeviceSignIn()}
      finish={finish}
      why={{
        denied: t("settings.services.trakt.denied"),
        expired: t("settings.services.trakt.expired"),
        refused: t("settings.services.trakt.refused"),
      }}
    />
  );
}
