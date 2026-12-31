import { expect, test } from "bun:test";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

// docs/screenshots.md: the README's pictures are of open films and of public domain works, credited at its end.
const ROOT = join(import.meta.dir, "..");
const readme = readFileSync(join(ROOT, "README.md"), "utf8");
const local = [...readme.matchAll(/(?:src="|\]\()(readme-images\/[^")]+)/g)].map((m) => m[1]);

test("every picture the README shows is in the repository", () => {
  expect(local.length).toBeGreaterThan(0);
  for (const path of local) expect(existsSync(join(ROOT, path)), path).toBe(true);
});

test("readme-images holds only what the README shows", () => {
  const files = readdirSync(join(ROOT, "readme-images")).filter((f) => f !== "holder.txt");
  expect(files.map((f) => `readme-images/${f}`).sort()).toEqual([...new Set(local)].sort());
});

// What can be seen in the pictures (docs/screenshots.md). A picture that isn't here fails, so that its credits get looked at.
const CREDITS: Record<string, string> = {
  Sintel: "© copyright Blender Foundation | durian.blender.org",
  "Tears of Steel": "(CC) Blender Foundation | mango.blender.org",
  "Big Buck Bunny": "(c) copyright 2008, Blender Foundation / www.bigbuckbunny.org",
  "Elephants Dream": "(c) copyright 2006, Blender Foundation / Netherlands Media Art Institute / www.elephantsdream.org",
  Spring: "© Blender Foundation | cloud.blender.org/spring",
  "Coffee Run": "Blender Foundation",
  "Sprite Fright": "Blender Studio",
  "Wing It!": "Blender Studio",
  NASA: "doesn't endorse Polarity",
  "Cleveland Museum of Art": "invented",
  iPad: "bibelmouse",
};
const SEEN: Record<string, string[]> = {
  home: ["Tears of Steel", "Sintel", "Sprite Fright", "NASA", "Cleveland Museum of Art", "iPad"],
  search: ["Sintel", "Sprite Fright", "Spring", "Coffee Run", "Wing It!", "Big Buck Bunny", "Tears of Steel", "Elephants Dream", "Cleveland Museum of Art", "iPad"],
  player: ["Sintel", "iPad"],
  anime: ["Cleveland Museum of Art", "iPad"],
  party: ["Sintel", "iPad"],
};

test("everything in the pictures is credited", () => {
  const credits = readme.slice(readme.indexOf("Image credits"));
  for (const path of local) {
    const seen = SEEN[path.replace(/^readme-images\/|\.webp$/g, "")];
    expect(seen, path).toBeDefined();
    for (const what of seen) {
      const line = credits.split("\n").find((l) => l.startsWith("- ") && l.includes(what));
      expect(line, `${what} in ${path}`).toContain(CREDITS[what]);
    }
  }
});
