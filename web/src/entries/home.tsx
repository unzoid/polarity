import { render } from "solid-js/web";
import "../styles.css";
import { Layout } from "../components/Layout";
import { Hero } from "../components/home/Hero";
import { Showcase } from "../components/home/Showcase";
import { FeatureGrid } from "../components/home/FeatureGrid";
import { OpenSource } from "../components/home/OpenSource";
import { Faq } from "../components/home/Faq";
import { DownloadCta } from "../components/home/DownloadCta";
import { Footnotes, Ref } from "../components/home/Footnotes";
import { STAGE_SHOTS } from "../data/shots";

function Home() {
  return (
    <Layout>
      <Hero />

      <Showcase
        id="features"
        secondaryId="search"
        layout="wide"
        title="Search by description"
        body={
          <>
            Type something like “slow burn mystery, not scary” and Polarity turns it into filters you can see and
            remove, such as genre, mood, runtime and what to leave out. The search index runs on your computer.
            <Ref n={3} />
          </>
        }
        shot={STAGE_SHOTS.search}
        preset="flat"
        focus={[0.42, 0.24]}
        poles="spectrum"
      />

      <Showcase
        id="watch-together"
        layout="text-left"
        title="Watch parties"
        body="Start a party from the player and friends join with a six-character code. Everyone’s player stays in sync, and the host decides who controls playback."
        note="Watch parties need a free account."
        shot={STAGE_SHOTS.party}
        preset="oblique"
        focus={[0.8, 0.44]}
        poles="violet"
      />

      <Showcase
        id="tv"
        layout="text-right"
        title="TV mode"
        body={
          <>
            TV mode turns your desktop screen into a TV-like interface you can control with any gamepad or remote. Press{" "}
            <kbd class="text-kbd">F10</kbd> to switch to it and back.
          </>
        }
        note={
          <>
            Android TV and Apple TV apps are on the{" "}
            <a
              href="/roadmap/"
              class="underline underline-offset-4 transition-colors duration-150 hover:text-[var(--ink-2)]"
            >
              roadmap
            </a>
            .
          </>
        }
        shot={STAGE_SHOTS.tv}
        preset="macro"
        focus={[0.16, 0.7]}
        poles="cool"
      />

      <Showcase
        id="anime"
        layout="text-left"
        title="Anime"
        body={
          <>
            Anime has its own section with airing schedules and rankings.
            <Ref n={2} /> Filler and recap episodes are marked on the episode list, and you can skip them.
            <Ref n={1} />
          </>
        }
        shot={STAGE_SHOTS.anime}
        preset="oblique-left"
        focus={[0.56, 0.7]}
        poles="warm"
      />

      <FeatureGrid />
      <OpenSource />
      <Faq />
      <DownloadCta />
      <Footnotes />
    </Layout>
  );
}

render(() => <Home />, document.getElementById("root")!);
