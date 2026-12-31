import { render } from "solid-js/web";
import "../styles.css";
import { Layout } from "../components/Layout";
import { DownloadCta } from "../components/home/DownloadCta";
import { Faq } from "../components/home/Faq";
import { Footnotes } from "../components/home/Footnotes";
import { Hero } from "../components/home/Hero";
import { Languages } from "../components/home/Languages";
import { Library } from "../components/home/Library";
import { OpenSource } from "../components/home/OpenSource";
import { Overview } from "../components/home/Overview";
import { Player } from "../components/home/Player";
import { Search } from "../components/home/Search";
import { Anime, Party, Tv } from "../components/home/Together";

function Home() {
  return (
    <Layout>
      <Hero />
      <Overview />
      <Search />
      <Library />
      <Player />
      <Party />
      <Tv />
      <Anime />
      <Languages />
      <OpenSource />
      <Faq />
      <DownloadCta />
      <Footnotes />
    </Layout>
  );
}

render(() => <Home />, document.getElementById("root")!);
