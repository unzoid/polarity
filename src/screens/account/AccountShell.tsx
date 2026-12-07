import "../../styles/account.css";
import { useEffect, type ReactNode } from "react";
import logo from "../../assets/polarity-white.png";
import { FlutedGlow } from "../../components/FlutedGlow";
import { SignInArtwork } from "../../components/SignInArtwork";
import { WindowControls } from "../../components/WindowControls";
import { KEY_DIRS, move, ownsArrows } from "../../tv/spatial";
import { playSound } from "../../tv/sounds";
import { useTvMode } from "../../tv/tvMode";

export function AccountShell({ children, header, plain = false, leaving = false, handoffGo = false }: { children: ReactNode; header?: ReactNode; plain?: boolean; leaving?: boolean; handoffGo?: boolean }) {
  const tv = useTvMode();
  useEffect(() => {
    if (!tv || leaving) return;
    const onKey = (e: KeyboardEvent) => {
      const dir = KEY_DIRS[e.key];
      if (!dir || e.defaultPrevented) return;
      const hasMod = e.shiftKey || e.ctrlKey || e.metaKey || e.altKey;
      if (ownsArrows(e.target, hasMod ? undefined : dir)) return;
      e.preventDefault();
      playSound(move(dir) ? "move" : "edge");
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [tv, leaving]);

  return (
    <div className="account-shell" data-plain={plain || undefined} data-leaving={leaving || undefined} data-handoff-go={handoffGo || undefined} data-nav-scope={tv || undefined}>
      {plain ? <SignInArtwork className="si-artwork" /> : <FlutedGlow className="account-glow" paused={leaving} />}
      <header className="account-bar" data-tauri-drag-region>
        <span className="account-brand" data-tauri-drag-region>
          {!plain && <img className="brand-logo wordmark" src={logo} alt="Polarity" draggable={false} />}
        </span>
        {header}
        {!tv && <WindowControls />}
      </header>
      <main className="account-main">{children}</main>
    </div>
  );
}
