/** Detects locally whether an add-on manifest link appears to embed an API key, token, or password. */
const KEY_NAME = /^(?:api[-_]?key|apikey|key|token|access[-_]?token|auth|authorization|secret|password|passwd|pass|pwd|sig|signature|session|sid)$|(?:key|token|secret|password)$/i;
const tokenLike = (text: string) =>
  text.length >= 20 && /^[A-Za-z0-9._~+/=%-]+$/.test(text) && (text.match(/[A-Za-z](?=\d)|\d(?=[A-Za-z])/g)?.length ?? 0) >= 4;
const keyedPair = (name: string, value: string) => (!!value && KEY_NAME.test(name)) || tokenLike(value);
const decode = (text: string) => { try { return decodeURIComponent(text); } catch { return text; } };

function unbase64(text: string): string | null {
  if (text.length < 8 || !/^[A-Za-z0-9+/_-]+={0,2}$/.test(text)) return null;
  try {
    const bytes = atob(text.replace(/-/g, "+").replace(/_/g, "/"));
    return /^[\t\n\r\x20-\x7e\x80-\xff]*$/.test(bytes) ? bytes : null;
  } catch { return null; }
}

function valueHasKey(v: unknown, name = ""): boolean {
  if (typeof v === "string") return keyedPair(name, v);
  if (Array.isArray(v)) return v.some((x) => valueHasKey(x, name));
  return !!v && typeof v === "object" && Object.entries(v).some(([k, x]) => valueHasKey(x, k));
}

function configHasKey(text: string): boolean {
  const trimmed = text.trim();
  if (trimmed.startsWith("{") || trimmed.startsWith("[")) { try { return valueHasKey(JSON.parse(trimmed)); } catch {} }
  return trimmed.split(/[&|;,]/).some((pair) => {
    const at = pair.indexOf("=");
    return at < 0 ? tokenLike(pair) : keyedPair(pair.slice(0, at).trim(), pair.slice(at + 1).trim());
  });
}

function partHasKey(raw: string): boolean {
  const text = decode(raw);
  if (!text) return false;
  const inner = unbase64(text);
  return inner && /^\s*[[{]|=/.test(inner) ? configHasKey(inner) : tokenLike(text) || (/[={]/.test(text) && configHasKey(text));
}

export function linkHasKey(link: string): boolean {
  let url: URL;
  try { url = new URL(link.trim()); } catch { return false; }
  if (url.username || url.password) return true;
  for (const [name, value] of url.searchParams) if ((value && KEY_NAME.test(name)) || partHasKey(value)) return true;
  return (url.hash.length > 1 && partHasKey(url.hash.slice(1))) || url.pathname.split("/").some(partHasKey);
}
