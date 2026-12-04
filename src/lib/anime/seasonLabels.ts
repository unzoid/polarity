const word = (w: string) => w.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");
const BARE = /^(the\s+)?(((part|cour|season|movie|film|chapter|vol(ume)?\.?)\s*)?([0-9]+|[ivx]+)|(\d+(st|nd|rd|th)\s+)?(season|part|cour|movie))$/i;
const trimSep = (s: string) => s.replace(/^[\s:\-–—~|,.]+/, "").trim();

function strip(title: string, base: string): { rest: string; shared: number } {
  const [want, words] = [base.split(/\s+/).map(word).filter(Boolean), title.split(/\s+/)];
  let [n, b] = [0, 0];
  while (n < words.length && b < want.length) {
    const w = word(words[n]);
    if (!w) n++;
    else if (w === want[b]) (n++, b++);
    else break;
  }
  return { rest: b > 0 ? trimSep(words.slice(n).join(" ")) : "", shared: b };
}

export function distinctLabels(titles: (string | (string | null | undefined)[])[], fallbacks: string[]) {
  const variants = titles.map((t) => (Array.isArray(t) ? t : [t]));
  const base = variants[0] ?? [];
  return variants
    .map((t, i) => {
      if (i === 0) return fallbacks[0];
      for (let k = 0; k < t.length; k++) {
        if (!t[k] || !base[k]) continue;
        const { rest, shared } = strip(t[k]!, base[k]!);
        if (shared > 0) return rest || fallbacks[i];
      }
      return t[0] || fallbacks[i];
    })
    .map((label, i, all) => {
      const arc = all.slice(1, i).filter((p) => !/^(season|part|cour|movie)\b/i.test(p) && label.startsWith(`${p} `)).sort((a, b) => b.length - a.length)[0];
      const rest = arc && trimSep(label.slice(arc.length));
      return rest && !BARE.test(rest) ? rest : label;
    });
}
