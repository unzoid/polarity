// Supabase Auth email templates (supabase/email-templates/*.html), generated from one typed spec so
// both emails share a layout. Paste the generated files into the Supabase dashboard's email templates.
//
//   bun scripts/emailTemplates.ts write   regenerates the files
//   bun scripts/emailTemplates.ts check   exits non-zero when a committed file differs from the generator
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { PRIVACY_URL, TERMS_URL } from "../src/lib/settings/legal";

export const EMAIL_PALETTE = {
  light: {
    bg: "#FFFFFF",
    ink: "#141318",
    sub: "#55535E",
    muted: "#6E6C77",
    divider: "#EAE9EE",
    accent: "#7B3FE4",
    buttonBg: "#7B3FE4",
    buttonTop: "#8B55EE",
    buttonText: "#FFFFFF",
  },
  dark: {
    bg: "#0C0C0F",
    ink: "#F5F4F7",
    sub: "#9E9CA8",
    muted: "#8E8C97",
    divider: "#222128",
    accent: "#C7A4FF",
    buttonBg: "#7B3FE4",
    buttonTop: "#8B55EE",
    buttonText: "#FFFFFF",
  },
} as const;

/** `text.html` is trusted markup from this file; `button` and `fallbackUrl` values are escaped. */
export type EmailBlock =
  | { kind: "code"; value: string }
  | { kind: "text"; html: string; tone?: "primary" | "muted" }
  | { kind: "button"; label: string; href: string }
  | { kind: "fallbackUrl"; label: string; href: string };

export interface EmailTemplateSpec {
  id: string;
  filename: string;
  title: string;
  preheader: string;
  heading: string;
  subheading: string;
  blocks: EmailBlock[];
}

export const SITE_URL = "https://getpolar.app";
export const SUPPORT_EMAIL = "support@getpolar.app";
export const GITHUB_URL = "https://github.com/unzoid/polarity";
export const ICON_URL = `${SITE_URL}/brand/email-icon.png`;
export const WORDMARK_URL = `${SITE_URL}/brand/email-wordmark.png`;

const EXPIRY = "This code expires in 1 hour and can only be used once.";

export const EMAIL_TEMPLATES: readonly EmailTemplateSpec[] = [
  {
    id: "code",
    filename: "supabase/email-templates/code.html",
    title: "Your Polarity sign-in code",
    preheader: "Your Polarity sign-in code is {{ .Token }}. It expires in 1 hour.",
    heading: "Sign in to Polarity",
    subheading: "Here is your verification code",
    blocks: [
      { kind: "code", value: "{{ .Token }}" },
      { kind: "text", html: "Enter this code in Polarity to finish signing in. No password needed." },
      {
        kind: "text",
        tone: "muted",
        html: `${EXPIRY} Sent to <span class="email-addr">{{ .Email }}</span>. If you didn&rsquo;t request it, you can safely ignore this email.`,
      },
    ],
  },
  {
    id: "email-change",
    filename: "supabase/email-templates/email-change.html",
    title: "Confirm your new Polarity email",
    preheader: "Your code to change your Polarity email address is {{ .Token }}.",
    heading: "Confirm your new email",
    subheading: "Here is your verification code",
    blocks: [
      { kind: "code", value: "{{ .Token }}" },
      {
        kind: "text",
        html: 'Your account email is changing from <span class="email-addr">{{ .Email }}</span> to <span class="email-addr">{{ .NewEmail }}</span>. Enter this code in Polarity under Settings &rarr; Account &rarr; Email address.',
      },
      {
        kind: "text",
        tone: "muted",
        html: `${EXPIRY} If you didn&rsquo;t ask for this change, don&rsquo;t enter the code and your address will stay the same.`,
      },
    ],
  },
];

const L = EMAIL_PALETTE.light;
const D = EMAIL_PALETTE.dark;
const FONT = "Inter,-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,Helvetica,Arial,sans-serif";

const escapeHtml = (s: string) =>
  s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

const INTER_LATIN =
  "U+0000-00FF, U+0131, U+0152-0153, U+02BB-02BC, U+02C6, U+02DA, U+02DC, U+0304, U+0308, U+0329, U+2000-206F, U+20AC, U+2122, U+2191-2193, U+2197, U+2212, U+2215, U+FEFF, U+FFFD";
const INTER_WOFF2 = "https://fonts.gstatic.com/s/inter/v20/UcC73FwrK3iLTeHuS_nVMrMxCp50SjIa1ZL7W0Q5nw.woff2";
const INTER_WOFF: Record<number, string> = {
  400: "https://fonts.gstatic.com/s/inter/v20/UcCO3FwrK3iLTeHuS_nVMrMxCp50SjIw2boKoduKmMEVuLyfMZs.woff",
  500: "https://fonts.gstatic.com/s/inter/v20/UcCO3FwrK3iLTeHuS_nVMrMxCp50SjIw2boKoduKmMEVuI6fMZs.woff",
  600: "https://fonts.gstatic.com/s/inter/v20/UcCO3FwrK3iLTeHuS_nVMrMxCp50SjIw2boKoduKmMEVuGKYMZs.woff",
  700: "https://fonts.gstatic.com/s/inter/v20/UcCO3FwrK3iLTeHuS_nVMrMxCp50SjIw2boKoduKmMEVuFuYMZs.woff",
};

// Web fonts sit in their own block, hidden from Outlook for Windows: a client that rejects
// @font-face then drops only this block, never the layout and dark-mode rules.
const fontHead = () => {
  const faces = Object.entries(INTER_WOFF)
    .map(
      ([weight, woff]) =>
        `@font-face { font-family: 'Inter'; font-style: normal; font-weight: ${weight}; font-display: swap; src: url(${INTER_WOFF2}) format('woff2'), url(${woff}) format('woff'); unicode-range: ${INTER_LATIN}; }`,
    )
    .join("\n");
  return `<!--[if !mso]><!-->
<style type="text/css">
${faces}
</style>
<link href="https://fonts.googleapis.com/css2?family=Inter:wght@400;500;600;700&amp;display=swap" rel="stylesheet" />
<!--<![endif]-->`;
};

const mainStyle = `<style type="text/css">
:root { color-scheme: light dark; supported-color-schemes: light dark; }
body { margin: 0 !important; padding: 0 !important; width: 100% !important; -webkit-text-size-adjust: 100%; -ms-text-size-adjust: 100%; }
table, td { border-collapse: collapse; mso-table-lspace: 0pt; mso-table-rspace: 0pt; }
img { border: 0; outline: none; text-decoration: none; -ms-interpolation-mode: bicubic; display: block; }
#MessageViewBody a { color: inherit; text-decoration: none; font-size: inherit; font-family: inherit; font-weight: inherit; line-height: inherit; }
u + .email-body a { color: inherit; text-decoration: none; font-size: inherit; font-family: inherit; font-weight: inherit; line-height: inherit; }
.email-addr a { color: inherit !important; text-decoration: none !important; }
@media only screen and (max-width: 520px) {
  .email-outer { padding: 32px 20px 44px !important; }
}
@media (prefers-color-scheme: dark) {
  .email-bg { background-color: ${D.bg} !important; }
  .email-ink { color: ${D.ink} !important; }
  .email-sub { color: ${D.sub} !important; }
  .email-muted { color: ${D.muted} !important; }
  .email-divider { border-top-color: ${D.divider} !important; }
  .email-accent { color: ${D.accent} !important; }
  .email-footer-link { color: ${D.muted} !important; }
  .email-btn { background-color: ${D.buttonBg} !important; }
  .email-btn a { color: ${D.buttonText} !important; }
}
</style>`;

// Attribute selectors live apart from mainStyle so Gmail's CSS sanitizer never drops layout rules.
const appleLinkStyle = `<style type="text/css">
a[x-apple-data-detectors] { color: inherit !important; text-decoration: none !important; font-size: inherit !important; font-family: inherit !important; font-weight: inherit !important; line-height: inherit !important; }
</style>`;

// Outlook.com and Outlook mobile mark dark mode with attributes.
const outlookDarkStyle = `<style type="text/css">
[data-ogsb] .email-bg { background-color: ${D.bg} !important; }
[data-ogsc] .email-ink { color: ${D.ink} !important; }
[data-ogsc] .email-sub { color: ${D.sub} !important; }
[data-ogsc] .email-muted { color: ${D.muted} !important; }
[data-ogsc] .email-divider { border-top-color: ${D.divider} !important; }
[data-ogsc] .email-accent { color: ${D.accent} !important; }
[data-ogsc] .email-footer-link { color: ${D.muted} !important; }
[data-ogsb] .email-btn { background-color: ${D.buttonBg} !important; }
[data-ogsc] .email-btn a { color: ${D.buttonText} !important; }
</style>`;

const msoStyle = `<!--[if mso]>
<style type="text/css">body, table, td, a, h1, p, span { font-family: 'Segoe UI', Helvetica, Arial, sans-serif !important; }</style>
<![endif]-->`;

const textStyle = (size: number, lineHeight: number, color: string) =>
  `font-family:${FONT};font-size:${size}px;line-height:${lineHeight}px;color:${color};`;

function renderBlock(block: EmailBlock, last: boolean): string {
  const after = (padding: number) => (last ? 48 : padding);
  switch (block.kind) {
    case "code":
      return `<tr><td align="left" class="email-ink" style="padding-bottom:${after(32)}px;${textStyle(32, 38, L.ink)}font-weight:600;letter-spacing:0.04em;font-variant-numeric:tabular-nums;">${escapeHtml(block.value)}</td></tr>`;
    case "text":
      return block.tone === "muted"
        ? `<tr><td align="left" class="email-muted" style="padding-bottom:${after(22)}px;${textStyle(13, 20, L.muted)}">${block.html}</td></tr>`
        : `<tr><td align="left" class="email-ink" style="padding-bottom:${after(22)}px;${textStyle(14, 22, L.ink)}">${block.html}</td></tr>`;
    case "button": {
      const href = escapeHtml(block.href);
      const label = escapeHtml(block.label);
      const vmlWidth = Math.round(block.label.length * 8 + 44);
      return `<tr><td align="left" style="padding-bottom:${after(28)}px;">
<!--[if mso]>
<v:roundrect xmlns:v="urn:schemas-microsoft-com:vml" xmlns:w="urn:schemas-microsoft-com:office:word" href="${href}" style="height:42px;v-text-anchor:middle;width:${vmlWidth}px;" arcsize="50%" stroke="f" fillcolor="${L.buttonBg}"><w:anchorlock/><center style="color:${L.buttonText};font-family:'Segoe UI',Arial,sans-serif;font-size:14px;font-weight:500;">${label}</center></v:roundrect>
<![endif]-->
<!--[if !mso]><!-->
<table role="presentation" cellpadding="0" cellspacing="0" border="0"><tr><td class="email-btn" bgcolor="${L.buttonBg}" style="border-radius:999px;background-color:${L.buttonBg};background-image:linear-gradient(180deg,${L.buttonTop} 0%,${L.buttonBg} 100%);box-shadow:inset 0 1px 0 rgba(255,255,255,0.18);"><a href="${href}" target="_blank" style="display:inline-block;padding:11px 22px;font-family:${FONT};font-size:14px;line-height:20px;font-weight:500;color:${L.buttonText};text-decoration:none;border-radius:999px;">${label}</a></td></tr></table>
<!--<![endif]-->
</td></tr>`;
    }
    case "fallbackUrl": {
      const href = escapeHtml(block.href);
      return `<tr><td align="left" class="email-muted" style="padding-bottom:${after(22)}px;${textStyle(13, 20, L.muted)}">${escapeHtml(block.label)}<br /><a href="${href}" target="_blank" class="email-accent" style="color:${L.accent};text-decoration:underline;word-break:break-all;">${href}</a></td></tr>`;
    }
  }
}

const FOOTER_LINKS: readonly [string, string][] = [
  ["Website", SITE_URL],
  ["GitHub", GITHUB_URL],
  ["Privacy Policy", PRIVACY_URL],
  ["Terms", TERMS_URL],
];

const footer = () => {
  const links = FOOTER_LINKS.map(
    ([label, href]) =>
      `<a href="${href}" target="_blank" class="email-footer-link" style="color:${L.muted};text-decoration:underline;">${label}</a>`,
  ).join("&nbsp;&nbsp;&nbsp; ");
  return `<tr><td align="left" class="email-divider" style="border-top:1px solid ${L.divider};padding-top:32px;padding-bottom:22px;"><a href="${SITE_URL}" target="_blank"><img src="${WORDMARK_URL}" width="90" height="24" alt="Polarity" style="display:block;width:90px;height:24px;border:0;" /></a></td></tr>
<tr><td align="left" class="email-muted" style="padding-bottom:10px;${textStyle(13, 20, L.muted)}">Questions or feedback? Get in touch with us at <a href="mailto:${SUPPORT_EMAIL}" class="email-accent" style="color:${L.accent};text-decoration:underline;">${SUPPORT_EMAIL}</a></td></tr>
<tr><td align="left" class="email-muted" style="padding-bottom:26px;${textStyle(13, 20, L.muted)}">${links}</td></tr>
<tr><td align="left" class="email-muted" style="${textStyle(12, 18, L.muted)}">&copy; 2026 Polarity. An account syncs your profiles, library and watch history across devices.</td></tr>`;
};

// Zero-width joiners after the preheader keep the inbox snippet from running into the body text.
const PREHEADER_SPACER = "&#847;&zwnj;&nbsp;".repeat(80);

export function renderEmail(spec: EmailTemplateSpec): string {
  const headingPadding = spec.blocks[0]?.kind === "text" ? 28 : 36;
  const blocks = spec.blocks.map((block, i) => renderBlock(block, i === spec.blocks.length - 1)).join("\n");
  return `<!DOCTYPE html>
<html lang="en" xmlns="http://www.w3.org/1999/xhtml" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<meta http-equiv="X-UA-Compatible" content="IE=edge" />
<meta name="x-apple-disable-message-reformatting" />
<meta name="format-detection" content="telephone=no, date=no, address=no, email=no, url=no" />
<meta name="color-scheme" content="light dark" />
<meta name="supported-color-schemes" content="light dark" />
<title>${spec.title}</title>
<!--[if mso]>
<noscript><xml><o:OfficeDocumentSettings><o:AllowPNG/><o:PixelsPerInch>96</o:PixelsPerInch></o:OfficeDocumentSettings></xml></noscript>
<![endif]-->
${fontHead()}
${mainStyle}
${appleLinkStyle}
${outlookDarkStyle}
${msoStyle}
</head>
<body class="email-body email-bg" style="margin:0;padding:0;width:100%;background-color:${L.bg};-webkit-text-size-adjust:100%;-ms-text-size-adjust:100%;-webkit-font-smoothing:antialiased;-moz-osx-font-smoothing:grayscale;">
<div style="display:none;font-size:1px;line-height:1px;max-height:0;max-width:0;opacity:0;overflow:hidden;mso-hide:all;">${spec.preheader}${PREHEADER_SPACER}</div>
<table role="presentation" class="email-bg" width="100%" cellpadding="0" cellspacing="0" border="0" bgcolor="${L.bg}" style="width:100%;background-color:${L.bg};">
<tr><td align="center" class="email-outer" style="padding:48px 24px 56px;">
<!--[if mso]><table role="presentation" width="460" align="center" cellpadding="0" cellspacing="0" border="0"><tr><td><![endif]-->
<table role="presentation" width="460" cellpadding="0" cellspacing="0" border="0" style="width:100%;max-width:460px;">
<tr><td align="left" style="padding-bottom:40px;"><img src="${ICON_URL}" width="36" height="36" alt="Polarity" style="display:block;width:36px;height:36px;border:0;" /></td></tr>
<tr><td align="left" style="padding-bottom:${headingPadding}px;">
<h1 class="email-ink" style="margin:0;font-family:${FONT};font-size:20px;line-height:28px;font-weight:600;letter-spacing:-0.02em;color:${L.ink};">${spec.heading}</h1>
<p class="email-sub" style="margin:2px 0 0;font-family:${FONT};font-size:20px;line-height:28px;font-weight:400;letter-spacing:-0.015em;color:${L.sub};">${spec.subheading}</p>
</td></tr>
${blocks}
${footer()}
</table>
<!--[if mso]></td></tr></table><![endif]-->
</td></tr>
</table>
</body>
</html>
`;
}

const ROOT = join(import.meta.dir, "..");

if (import.meta.main) {
  const mode = process.argv[2];
  if (mode !== "write" && mode !== "check") {
    console.error("Usage: bun scripts/emailTemplates.ts write|check");
    process.exit(1);
  }
  let drift = 0;
  for (const spec of EMAIL_TEMPLATES) {
    const path = join(ROOT, spec.filename);
    const html = renderEmail(spec);
    if (mode === "write") {
      writeFileSync(path, html);
      console.log(`wrote ${spec.filename}`);
      continue;
    }
    let current = "";
    try {
      current = readFileSync(path, "utf8");
    } catch {}
    if (current === html) {
      console.log(`ok ${spec.filename}`);
    } else {
      drift++;
      console.error(`drift ${spec.filename}: run bun scripts/emailTemplates.ts write`);
    }
  }
  if (drift) process.exit(1);
}
