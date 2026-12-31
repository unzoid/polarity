import { render } from "solid-js/web";
import "../styles.css";
import { Layout } from "../components/Layout";
import { Hero } from "../components/home/Hero";
import { Showcase } from "../components/home/Showcase";
import { AlsoInPolarity, WhileYouWatch } from "../components/home/FeatureGrid";
import { OpenSource } from "../components/home/OpenSource";
import { Faq } from "../components/home/Faq";
import { DownloadCta } from "../components/home/DownloadCta";
import { Footnotes, Ref } from "../components/home/Footnotes";
import { Service } from "../components/Service";
import { PARTS, SHOTS } from "../data/shots";

function Home() {
  return (
    <Layout>
      <Hero />

      <Showcase
        id="features"
        layout="wide"
        ground="night"
        title="The player"
        body="Open a file or drop it on the window. Polarity plays most formats, HDR and Dolby Vision included. Point at the timeline to see that part of the film."
        sky={{ tone: "night", x: 0.5, y: 0.42, zoom: 1, soft: 1.2, detail: 0.6, light: 0.25 }}
        shot={SHOTS.seek}
        pose={{ left: 12, top: 11, width: 78, turn: "rotateX(18deg) rotateY(14deg) rotateZ(-4deg)" }}
        small={{ left: 8, top: 9, width: 98, turn: "rotateX(18deg) rotateY(16deg) rotateZ(-4deg)" }}
      />

      <Showcase
        id="search"
        layout="wide"
        ground="ice"
        title="Smart search"
        body="Can’t remember the title? Describe it. “Animated rabbit vs three bullies” finds Big Buck Bunny. You can also ask for a mood, a decade, or something like a film you already know."
        note="Descriptions work best in English."
        sky={{ tone: "ice", x: 0.5, y: 0.42, zoom: 1, soft: 1.4, detail: 0.6, light: 0.4 }}
        fade={[0.6, 0.9, 0.75]}
        shot={SHOTS.search}
        pose={{ left: 11, top: 13, width: 78, turn: "rotateX(18deg) rotateY(-14deg) rotateZ(4deg)" }}
        small={{ left: 7, top: 12, width: 86, turn: "rotateX(18deg) rotateY(-14deg) rotateZ(4deg)" }}
      />

      <WhileYouWatch />

      <Showcase
        id="library"
        layout="text-left"
        ground="cream"
        title="Your library"
        body={
          <>
            Your list, your history and whatever you’re halfway through. Sign in and it’s the same on your other
            computers. Polarity can also keep <Service of="trakt" /> and <Service of="simkl" /> up to date.
          </>
        }
        sky={{ tone: "cream", x: 0.3, y: 0.4, zoom: 0.8, soft: 1.4, detail: 0.6, light: 0.3 }}
        fade={[-0.5, 0.9, 0.75]}
        shot={SHOTS.library}
        pose={{ left: 12, top: 14, width: 118, turn: "rotateX(16deg) rotateY(-18deg) rotateZ(5deg)" }}
      />

      <Showcase
        id="watch-together"
        layout="text-right"
        ground="blue"
        title="Watch parties"
        body="Start one from the player and send your friends the six-character code. You all see the same moment, and if someone pauses, it pauses for everybody. The host can keep the controls to themselves."
        note="Everyone needs a free account."
        sky={{ tone: "blue", x: 0.7, y: 0.42, zoom: 0.8, soft: 1.4, detail: 0.6, light: 0.5 }}
        fade={[-0.2, 1, 0.7]}
        shot={SHOTS.player}
        lifted={{ part: PARTS.party, left: 72, top: 22, width: 27, by: 130 }}
        pose={{ left: -34, top: 14, width: 128, turn: "rotateX(14deg) rotateY(22deg) rotateZ(-4deg)" }}
        small={{ left: -44, top: 14, width: 128, turn: "rotateX(14deg) rotateY(22deg) rotateZ(-4deg)" }}
      />

      <Showcase
        id="tv"
        layout="text-left"
        ground="ice"
        title="On your TV"
        body={
          <>
            Cast a film from your computer to the TV with Chromecast or AirPlay. If the computer is already connected to
            it, press <kbd class="text-kbd">F10</kbd> for TV mode. Everything gets big enough to read from the couch, and
            a game controller, a remote or the arrow keys will do.
          </>
        }
        note={
          <>
            Apps for Android TV and Apple TV are on the{" "}
            <a href="/roadmap/" class="underline underline-offset-4 hover:text-ink">
              roadmap
            </a>
            .
          </>
        }
        sky={{ tone: "ice", x: 0.25, y: 0.5, zoom: 0.8, soft: 1.4, detail: 0.6, light: 0.4 }}
        fade={[0.2, 1, 0.7]}
        shot={SHOTS.tv}
        pose={{ left: 10, top: 18, width: 116, turn: "rotateX(10deg) rotateY(-24deg) rotateZ(3deg)" }}
      />

      <Showcase
        id="anime"
        layout="text-right"
        ground="cream"
        title="Anime"
        body={
          <>
            Anime has its own page, with what’s on this season.
            <Ref n={2} /> Filler episodes are marked and you can have them skipped.
            <Ref n={1} /> <Service of="anilist" /> and <Service of="myanimelist" /> follow along as you watch.
          </>
        }
        sky={{ tone: "dusk", x: 0.75, y: 0.5, zoom: 0.8, soft: 1.4, detail: 0.6, light: 0.3 }}
        fade={[0.5, 0.9, 0.75]}
        shot={SHOTS.anime}
        pose={{ left: -28, top: 14, width: 118, turn: "rotateX(16deg) rotateY(18deg) rotateZ(-5deg)" }}
      />

      <AlsoInPolarity />
      <OpenSource />
      <Faq />
      <DownloadCta />
      <Footnotes />
    </Layout>
  );
}

render(() => <Home />, document.getElementById("root")!);
