/** Lazy loader for Cloudflare Turnstile when Supabase Auth requests CAPTCHA verification. */
export const CAPTCHA_SITE_KEY = (import.meta.env.VITE_CAPTCHA_SITE_KEY as string | undefined) || undefined;

const SCRIPT_SRC = "https://challenges.cloudflare.com/turnstile/v0/api.js?render=explicit";

export interface Turnstile {
  render(
    el: HTMLElement,
    options: { sitekey: string; theme?: "dark" | "light" | "auto"; callback(token: string): void; "error-callback"?(): void; "expired-callback"?(): void },
  ): string;
  remove(id: string): void;
}

let loading: Promise<Turnstile> | null = null;

export const loadTurnstile = (): Promise<Turnstile> =>
  (loading ??= new Promise<Turnstile>((resolve, reject) => {
    const script = Object.assign(document.createElement("script"), {
      src: SCRIPT_SRC,
      async: true,
      onload: () => {
        const t = (window as { turnstile?: Turnstile }).turnstile;
        if (t) resolve(t);
        else reject(new Error("The check didn't load."));
      },
      onerror: () => {
        script.remove();
        reject(new Error("The check couldn't be loaded. Check your connection."));
      },
    });
    document.head.appendChild(script);
  }).catch((e) => { loading = null; throw e; }));
