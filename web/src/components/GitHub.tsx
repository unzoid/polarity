export const REPO_URL = "https://github.com/unzoid/polarity";

/** GitHub's mark (Octicons `mark-github`, MIT), used only as a link out. */
export function GitHubMark(props: { class?: string }) {
  return (
    <svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" class={props.class}>
      <path d="M8 0c4.42 0 8 3.58 8 8a8.013 8.013 0 0 1-5.45 7.59c-.4.08-.55-.17-.55-.38 0-.27.01-1.13.01-2.2 0-.75-.25-1.23-.54-1.48 1.78-.2 3.65-.88 3.65-3.95 0-.88-.31-1.59-.82-2.15.08-.2.36-1.02-.08-2.12 0 0-.67-.22-2.2.82-.64-.18-1.32-.27-2-.27-.68 0-1.36.09-2 .27-1.53-1.03-2.2-.82-2.2-.82-.44 1.1-.16 1.92-.08 2.12-.51.56-.82 1.28-.82 2.15 0 3.06 1.86 3.75 3.64 3.95-.23.2-.44.55-.51 1.07-.46.21-1.61.55-2.33-.66-.15-.24-.6-.83-1.23-.82-.67.01-.27.38.01.53.34.19.73.9.82 1.13.16.45.68 1.31 2.69.94 0 .67.01 1.3.01 1.49 0 .21-.15.45-.55.38A7.995 7.995 0 0 1 0 8c0-4.42 3.58-8 8-8Z" />
    </svg>
  );
}

/** Pill button linking to the repository. `variant="panel"` uses light-on-obsidian fill for the always-dark panel. */
export function GitHubButton(props: { label?: string; variant?: "default" | "panel"; class?: string }) {
  const isPanel = () => props.variant === "panel";
  return (
    <a
      href={REPO_URL}
      class={`press inline-flex h-12 items-center justify-center gap-2 rounded-full text-base font-medium whitespace-nowrap select-none ${
        isPanel()
          ? "bg-panel-ink px-6 text-[#0A0710] hover:opacity-90"
          : "material border border-edge bg-[color-mix(in_srgb,var(--canvas)_42%,transparent)] px-[22px] text-ink backdrop-blur-xl backdrop-saturate-150 hover:bg-[color-mix(in_srgb,var(--canvas)_58%,transparent)]"
      } ${props.class ?? ""}`}
      style={
        isPanel()
          ? undefined
          : {
              "backdrop-filter": "blur(18px) saturate(140%)",
              "-webkit-backdrop-filter": "blur(18px) saturate(140%)",
            }
      }
    >
      <GitHubMark class="size-4" />
      {props.label ?? "Source on GitHub"}
    </a>
  );
}
