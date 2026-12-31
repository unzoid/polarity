import { For } from "solid-js";
import { reveal } from "../../lib/reveal";
import { Heading } from "../Heading";

interface Ring {
  /** In `em`, as the width of a name is. A name stands on it more than once if there is room. */
  radius: number;
  times: number;
  names: [tag: string, name: string, width: number][];
}
/** As they call themselves: `LANGUAGES` in desktop/crates/backend/src/words.rs. The first ring is the closest one. */
const RINGS: Ring[] = [
  {
    radius: 24,
    times: 3,
    names: [
      ["en", "English", 3.6], ["ja", "日本語", 3], ["es", "Español", 4], ["hi", "हिन्दी", 2], ["nl", "Nederlands", 5.6],
      ["ar", "العربية", 2.7], ["fr", "Français", 4.2], ["ko", "한국어", 2.8], ["de", "Deutsch", 4.1],
    ],
  },
  {
    radius: 20.5,
    times: 3,
    names: [
      ["it", "Italiano", 3.8], ["uk", "Українська", 5.5], ["zh-Hans", "简体中文", 4], ["sv", "Svenska", 4], ["pl", "Polski", 3],
      ["pt", "Português (Brasil)", 8.5], ["th", "ไทย", 1.7], ["tr", "Türkçe", 3.5],
    ],
  },
  {
    radius: 17,
    times: 2,
    names: [
      ["ru", "Русский", 4], ["vi", "Tiếng Việt", 4.5], ["fi", "Suomi", 3], ["id", "Bahasa Indonesia", 8.1], ["cs", "Čeština", 3.6],
      ["zh-Hant", "繁體中文", 4], ["nb", "Norsk bokmål", 6.3], ["da", "Dansk", 2.9],
    ],
  },
];

/** The names with their place on the ring in radians, with the same room between all of them. The first one is in front. */
function around({ radius, times, names }: Ring) {
  const all = Array.from({ length: times }, () => names).flat();
  const room = (2 * Math.PI * radius - all.reduce((sum, [, , width]) => sum + width, 0)) / all.length;
  let at = -all[0][2] / 2;
  return all.map(([tag, name, width]) => {
    const place = (at + width / 2) / radius;
    at += width + room;
    return { tag, name, place };
  });
}

export function Languages() {
  return (
    <section id="languages" class="languages page relative overflow-clip bg-canvas pt-[var(--space-section)]">
      <div ref={reveal} class="reveal relative">
        <Heading title="25 languages" isCentred>
          The whole app is translated, and Arabic reads from right to left. You can also choose the languages for sound and
          subtitles.
        </Heading>
      </div>
      <ul class="sr-only">
        <For each={RINGS.flatMap(({ names }) => names)}>{([tag, name]) => <li lang={tag}>{name}</li>}</For>
      </ul>
      <div class="wheel" aria-hidden="true">
        <For each={RINGS}>
          {(ring, i) => (
            <div class="orbit" style={{ "--ring": i(), "--radius": ring.radius }}>
              <For each={around(ring)}>
                {({ tag, name, place }) => (
                  <span lang={tag} style={{ "--place": place }}>
                    {name}
                  </span>
                )}
              </For>
            </div>
          )}
        </For>
      </div>
    </section>
  );
}
