export interface AssStyle { name: string; font: string; alignment: number; }
export interface AssHeader { playResY: number; styles: AssStyle[]; }

export interface DialogueLook {
  font?: string;
  text?: { color: string; opacity: number };
  outline?: { width: number; color: string; opacity: number };
  box?: number;
}

const DEFAULT_PLAY_RES_Y = 288;
const DIALOGUE = /default|main|dialog|italic|^top|^alt|flashback|narrat|thought|overlap|internal|secondary/i;
const TYPESET = /sign|title|typeset|^ts\b|kara|^op\b|^ed\b|song|lyric|note|screen|insert|eyecatch|logo/i;
const round = (n: number) => String(Math.round(n * 100) / 100);

export function parseAssHeader(text: string): AssHeader {
  let playResY = 0;
  let format: string[] = [];
  const styles: AssStyle[] = [];
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim();
    const colon = line.indexOf(":");
    if (colon < 0) continue;
    const key = line.slice(0, colon).trim().toLowerCase();
    const value = line.slice(colon + 1).trim();
    if (key === "playresy") playResY = Number(value) || 0;
    else if (key === "format") format = value.split(",").map((f) => f.trim().toLowerCase());
    else if (key === "style" && format.includes("name")) {
      const fields = value.split(",");
      const at = (field: string) => fields[format.indexOf(field)]?.trim() ?? "";
      const name = at("name");
      if (name) styles.push({ name, font: at("fontname"), alignment: Number(at("alignment")) || 2 });
    }
  }
  return { playResY: playResY > 0 ? playResY : DEFAULT_PLAY_RES_Y, styles };
}

export function dialogueStyles(styles: AssStyle[]): AssStyle[] {
  const named = styles.filter((s) => DIALOGUE.test(s.name) && !TYPESET.test(s.name));
  if (named.length) return named;
  const bottom = styles.filter((s) => s.alignment === 2 && !TYPESET.test(s.name));
  return bottom.length ? bottom : styles.slice(0, 1);
}

export function assColor(hex: string, opacity = 100): string {
  const rgb = hex.replace("#", "").toUpperCase().padStart(6, "0");
  const alpha = Math.round(((100 - Math.max(0, Math.min(100, opacity))) / 100) * 255).toString(16).padStart(2, "0").toUpperCase();
  return `&H${alpha}${rgb.slice(4, 6)}${rgb.slice(2, 4)}${rgb.slice(0, 2)}`;
}

export function dialogueOverrides(header: AssHeader, look: DialogueLook): string[] {
  const toCanvas = header.playResY / 720;
  const fields: [string, string][] = [];
  if (look.font) fields.push(["Fontname", look.font], ["Bold", "0"]);
  if (look.text) fields.push(["PrimaryColour", assColor(look.text.color, look.text.opacity)]);
  if (look.box) {
    fields.push(["BorderStyle", "3"], ["OutlineColour", assColor("#000000", look.box)], ["Outline", round(Math.max(look.outline?.width ?? 1.6, 1) * toCanvas)], ["Shadow", "0"]);
  } else if (look.outline) {
    fields.push(["BorderStyle", "1"], ["Outline", round(look.outline.width * toCanvas)], ["OutlineColour", assColor(look.outline.color, look.outline.opacity)]);
    if (look.outline.width === 0) fields.push(["Shadow", "0"]);
  }
  const names = header.styles.length ? dialogueStyles(header.styles) : [{ name: "Default" }];
  return names.flatMap((s) => fields.map(([field, value]) => `${s.name}.${field}=${value}`));
}
