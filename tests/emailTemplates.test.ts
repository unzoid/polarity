import { describe, expect, test } from "bun:test";
import { existsSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { EMAIL_TEMPLATES, renderEmail, type EmailTemplateSpec } from "../scripts/emailTemplates";
import { PRIVACY_URL, TERMS_URL } from "../src/lib/settings/legal";

const ROOT = join(import.meta.dir, "..");
const files = EMAIL_TEMPLATES.map((spec) => ({ spec, html: readFileSync(join(ROOT, spec.filename), "utf8") }));

const styleBlocks = (html: string) => [...html.matchAll(/<style[^>]*>([\s\S]*?)<\/style>/g)].map((m) => m[1]);
const nonMso = (html: string) => [...html.matchAll(/<!--\[if !mso\]><!-->([\s\S]*?)<!--<!\[endif\]-->/g)].map((m) => m[1]);

test("the committed templates are exactly what the generator writes", () => {
  expect(files.map((f) => f.spec.filename).sort()).toEqual([
    "supabase/email-templates/code.html",
    "supabase/email-templates/email-change.html",
  ]);
  for (const { spec, html } of files) expect(html).toBe(renderEmail(spec));
});

describe.each(files.map((f) => [f.spec.id, f.html] as const))("%s.html", (id, html) => {
  test("keeps Supabase's Go placeholders and no sample addresses", () => {
    expect(html).toContain("{{ .Token }}");
    expect(html).toContain("{{ .Email }}");
    if (id === "email-change") expect(html).toContain("{{ .NewEmail }}");
    expect(html).not.toMatch(/example\.(com|org)|@test\.|you@|name@/i);
    // Every address in the email is either a placeholder or the support inbox.
    const addresses = html.match(/[\w.+-]+@[\w-]+\.[\w.]+/g) ?? [];
    expect(new Set(addresses)).toEqual(new Set(["support@getpolar.app"]));
  });

  test("uses the delta palette, never the old orange", () => {
    expect(html).not.toMatch(/#ff5b00|#ff4d00/i);
    for (const hex of ["#0C0C0F", "#141318", "#7B3FE4", "#C7A4FF"]) expect(html).toContain(hex);
    expect(html).toContain('<meta name="color-scheme" content="light dark" />');
    expect(html).toContain('<meta name="supported-color-schemes" content="light dark" />');
  });

  test("only references PNG images, each one shipped in web/public/brand", () => {
    const srcs = [...html.matchAll(/<img[^>]*\ssrc="([^"]+)"/g)].map((m) => m[1]);
    expect(srcs.length).toBe(2);
    expect(html).not.toMatch(/\.(svg|webp)\b/i);
    for (const src of srcs) {
      const name = src.match(/^https:\/\/getpolar\.app\/brand\/([\w-]+\.png)$/)?.[1];
      expect(name).toBeDefined();
      const path = join(ROOT, "web/public/brand", name!);
      expect(existsSync(path)).toBe(true);
    }
  });

  test("loads Inter for clients that allow web fonts and falls back cleanly elsewhere", () => {
    const hidden = nonMso(html).join("\n");
    expect(hidden).toContain('<link href="https://fonts.googleapis.com/css2?family=Inter:wght@400;500;600;700&amp;display=swap" rel="stylesheet" />');
    for (const weight of [400, 500, 600, 700]) expect(hidden).toContain(`font-weight: ${weight};`);
    expect(hidden).toContain("@font-face");
    expect(html).toMatch(/<!--\[if mso\]>\s*<style type="text\/css">body, table, td, a, h1, p, span \{ font-family: 'Segoe UI'/);

    const blocks = styleBlocks(html);
    const main = blocks.find((b) => b.includes("prefers-color-scheme: dark"));
    expect(main).toBeDefined();
    expect(main).not.toMatch(/@import|@font-face|\[|var\(--/);
    expect(blocks.some((b) => b.includes("a[x-apple-data-detectors]"))).toBe(true);
    expect(blocks.some((b) => b.includes("[data-ogsc]"))).toBe(true);
    for (const block of blocks) expect(new TextEncoder().encode(block).length).toBeLessThan(8192);

    const inlineFonts = [...html.matchAll(/style="[^"]*font-family:([^;"]+)/g)].map((m) => m[1]);
    expect(inlineFonts.length).toBeGreaterThan(0);
    for (const stack of inlineFonts) expect(stack.startsWith("Inter,")).toBe(true);
  });

  test("links to support, the site and the legal pages", () => {
    expect(html).toContain('href="mailto:support@getpolar.app"');
    for (const href of ["https://getpolar.app", "https://github.com/unzoid/polarity", PRIVACY_URL, TERMS_URL]) {
      expect(html).toContain(`href="${href}"`);
    }
  });
});

const PNG_SIGNATURE = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

test.each([
  ["email-icon.png", 144, 144],
  ["email-wordmark.png", 360, 96],
])("%s is a %ix%i PNG under 40 KB", (name, width, height) => {
  const path = join(ROOT, "web/public/brand", name);
  const bytes = readFileSync(path);
  expect([...bytes.subarray(0, 8)]).toEqual(PNG_SIGNATURE);
  expect(bytes.toString("ascii", 12, 16)).toBe("IHDR");
  expect(bytes.readUInt32BE(16)).toBe(width);
  expect(bytes.readUInt32BE(20)).toBe(height);
  expect(statSync(path).size).toBeLessThan(40 * 1024);
});

test("a button block renders a violet pill with an Outlook fallback and escaped values", () => {
  const spec: EmailTemplateSpec = {
    id: "link",
    filename: "unused.html",
    title: "Sign in",
    preheader: "Sign in",
    heading: "Sign in",
    subheading: "Use the link below",
    blocks: [
      { kind: "button", label: "Open <Polarity>", href: 'https://getpolar.app/?a=1&b="2"' },
      { kind: "fallbackUrl", label: "Or paste this link:", href: "https://getpolar.app/?a=1&b=2" },
    ],
  };
  const html = renderEmail(spec);
  const escapedHref = 'href="https://getpolar.app/?a=1&amp;b=&quot;2&quot;"';
  expect(html).toContain("<v:roundrect");
  expect(html).toContain('fillcolor="#7B3FE4"');
  expect(html).toMatch(/border-radius:999px;background-color:#7B3FE4;background-image:linear-gradient\(180deg,#8B55EE 0%,#7B3FE4 100%\)/);
  expect(html.split(escapedHref).length - 1).toBe(2); // VML and the HTML anchor
  expect(html).toContain(">Open &lt;Polarity&gt;</a>");
  expect(html).not.toContain("<Polarity>");
  expect(html).toContain('>https://getpolar.app/?a=1&amp;b=2</a>');
  expect(html).toContain("word-break:break-all;");
});
