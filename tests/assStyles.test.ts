import { describe, expect, test } from "bun:test";
import { assColor, dialogueOverrides, dialogueStyles, parseAssHeader } from "../src/components/player/assStyles";

const HEADER = [
  "[Script Info]", "ScriptType: v4.00+", "PlayResX: 1920", "PlayResY: 1080", "",
  "[V4+ Styles]",
  "Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding",
  "Style: Default,Rounded Sans,72,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,-1,0,0,0,100,100,0,0,1,3.6,1.5,2,120,120,60,1",
  "Style: Default - Italics,Rounded Sans,72,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,-1,-1,0,0,100,100,0,0,1,3.6,1.5,2,120,120,60,1",
  "Style: Sign - Shop,Brush Script,48,&H00202020,&H000000FF,&H00FFFFFF,&H00000000,0,0,0,0,100,100,0,0,1,0,0,8,10,10,10,1",
  "Style: OP Romaji,Thin Serif,54,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,0,8,10,10,10,1",
  "", "[Events]", "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text",
].join("\r\n");

describe("ASS header, styles, colours & overrides", () => {
  const header = parseAssHeader(HEADER);

  test("parses header PlayResY/styles, selects dialogue styles, and converts ASS colours", () => {
    expect([header.playResY, parseAssHeader("[Script Info]\nTitle: x").playResY]).toEqual([1080, 288]);
    expect(header.styles.map((s) => [s.name, s.font, s.alignment])).toEqual([
      ["Default", "Rounded Sans", 2], ["Default - Italics", "Rounded Sans", 2], ["Sign - Shop", "Brush Script", 8], ["OP Romaji", "Thin Serif", 8],
    ]);
    expect(dialogueStyles(header.styles).map((s) => s.name)).toEqual(["Default", "Default - Italics"]);
    const st = (name: string, alignment: number) => ({ name, font: "F", alignment });
    expect(dialogueStyles([st("Sign", 2), st("Speech", 2), st("Card", 8)]).map((s) => s.name)).toEqual(["Speech"]);
    expect(dialogueStyles([st("Card", 8), st("Banner", 7)]).map((s) => s.name)).toEqual(["Card"]);
    expect([assColor("#FFE45C"), assColor("#000000", 75), assColor("#FFFFFF", 0)]).toEqual(["&H005CE4FF", "&H40000000", "&HFFFFFFFF"]);
  });

  test("dialogueOverrides scopes colour, font, outline, box, and fallback Default style", () => {
    expect(dialogueOverrides(header, {})).toEqual([]);
    const col = dialogueOverrides(header, { text: { color: "#FFE45C", opacity: 100 } });
    expect(col).toEqual(["Default.PrimaryColour=&H005CE4FF", "Default - Italics.PrimaryColour=&H005CE4FF"]);
    expect(col.some((o) => /Fontname|Sign|OP/.test(o))).toBe(false);
    expect(dialogueOverrides(header, { font: "Segoe UI Semibold" })).toEqual([
      "Default.Fontname=Segoe UI Semibold", "Default.Bold=0", "Default - Italics.Fontname=Segoe UI Semibold", "Default - Italics.Bold=0",
    ]);
    const outline = dialogueOverrides(header, { outline: { width: 2.6, color: "#4A4A4A", opacity: 100 } });
    expect(outline).toContain("Default.Outline=3.9");
    expect(outline).toContain("Default.OutlineColour=&H004A4A4A");
    expect(dialogueOverrides(header, { outline: { width: 0, color: "#000000", opacity: 100 } })).toContain("Default.Shadow=0");
    const box = dialogueOverrides(header, { box: 75 });
    expect(box).toContain("Default.BorderStyle=3");
    expect(box).toContain("Default.OutlineColour=&H40000000");
    expect(dialogueOverrides(parseAssHeader(""), { text: { color: "#FFFFFF", opacity: 50 } })).toEqual(["Default.PrimaryColour=&H80FFFFFF"]);
  });
});
