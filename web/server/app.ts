import { Elysia } from "elysia";

const REPO = "unzoid/polarity";
export const RELEASES_PAGE = `https://github.com/${REPO}/releases/latest`;
const TTL_MS = 10 * 60 * 1000;

export type Platform = "windows" | "macos" | "linux" | "android" | "ios";
export type Installer = { label: string; url: string; size: number };
export type Release = { version: string; publishedAt: string | null; notes: string; platforms: Record<Platform, Installer[]> };
export type ClosedIssue = { number: number; title: string; url: string; closedAt: string; labels: string[] };

type GitHubRelease = { tag_name: string; published_at: string | null; html_url: string; assets: { name: string; browser_download_url: string; size: number }[] };
type GitHubIssue = { number: number; title: string; html_url: string; closed_at: string | null; state_reason?: string | null; pull_request?: unknown; labels: { name: string }[] };

const KINDS: { platform: Platform; test: RegExp; label: string }[] = [
  { platform: "windows", test: /-setup\.exe$/i, label: "Installer (.exe)" },
  { platform: "windows", test: /\.msi$/i, label: "Windows Installer (.msi)" },
  { platform: "macos", test: /[-_](aarch64|arm64)\.dmg$/i, label: "Apple silicon (.dmg)" },
  { platform: "macos", test: /[-_](x64|x86_64)\.dmg$/i, label: "Intel (.dmg)" },
  { platform: "macos", test: /[-_]universal\.dmg$/i, label: "Universal (.dmg)" },
  { platform: "linux", test: /\.AppImage$/i, label: "AppImage" },
  { platform: "linux", test: /\.deb$/i, label: "Debian / Ubuntu (.deb)" },
  { platform: "linux", test: /\.rpm$/i, label: "Fedora / openSUSE (.rpm)" },
  { platform: "android", test: /\.apk$/i, label: "APK (preview)" },
  { platform: "ios", test: /\.ipa$/i, label: "Unsigned IPA (preview)" },
];

async function ghJson<T>(path: string): Promise<T> {
  const res = await fetch(`https://api.github.com/repos/${REPO}/${path}`, {
    headers: { accept: "application/vnd.github+json", "user-agent": "polarity-web" },
    signal: AbortSignal.timeout(5000),
  });
  if (!res.ok) throw new Error(`GitHub responded ${res.status}`);
  return (await res.json()) as T;
}

function cached<T>(tag: string, load: () => Promise<T>, staleWhileRevalidate = false) {
  let entry: { at: number; value: T } | null = null;
  let inflight: Promise<T | null> | null = null;
  const refresh = () =>
    (inflight ??= load()
      .then((value) => ((entry = { at: Date.now(), value }), value))
      .catch((error) => (console.warn(`[${tag}] lookup failed:`, error), entry?.value ?? null))
      .finally(() => { inflight = null; }));
  return async (): Promise<T | null> => {
    if (entry && Date.now() - entry.at < TTL_MS) return entry.value;
    if (entry && staleWhileRevalidate) { void refresh(); return entry.value; }
    return refresh();
  };
}

const latestRelease = cached<Release>("release", async () => {
  const gh = await ghJson<GitHubRelease>("releases/latest");
  const platforms: Release["platforms"] = { windows: [], macos: [], linux: [], android: [], ios: [] };
  for (const kind of KINDS) {
    for (const a of gh.assets) if (kind.test.test(a.name)) platforms[kind.platform].push({ label: kind.label, url: a.browser_download_url, size: a.size });
  }
  return { version: gh.tag_name.replace(/^v/, ""), publishedAt: gh.published_at, notes: gh.html_url, platforms };
}, true);

const closedIssues = cached<ClosedIssue[]>("issues", async () =>
  (await ghJson<GitHubIssue[]>("issues?state=closed&sort=updated&per_page=40"))
    .filter((i) => !i.pull_request && i.closed_at && (i.state_reason ?? "completed") === "completed")
    .sort((a, b) => Date.parse(b.closed_at!) - Date.parse(a.closed_at!))
    .slice(0, 6)
    .map((i) => ({ number: i.number, title: i.title, url: i.html_url, closedAt: i.closed_at!, labels: i.labels.map((l) => l.name) })),
);

export const app = new Elysia({ prefix: "/api" })
  .get("/release", async ({ set }) => {
    const release = await latestRelease();
    if (!release) { set.status = 503; return { error: "Release info is unavailable right now.", fallback: RELEASES_PAGE }; }
    set.headers["cache-control"] = "public, max-age=300";
    return release;
  })
  .get("/issues", async ({ set }) => {
    const issues = await closedIssues();
    if (!issues) { set.status = 503; return { error: "Issue info is unavailable right now." }; }
    set.headers["cache-control"] = "public, max-age=300";
    return issues;
  });
