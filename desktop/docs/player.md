# The player

One bar, and nothing on the film that isn't used. Point at something and what belongs to it appears right above.

## Rules

- **The film is never darkened.** The glass itself is dark enough: white on it has a contrast of about 4.5 to 1, even
  over snow (`GlassVariant::Film`).
- **One piece of glass for one place.** The way back and what plays are one button in the upper left, which is lit, pressed and ringed as a whole. All else is in the
  bar. The buttons inside it have no glass of their own, only a light below the one that is pointed at.
- **What leaves is not woken.** Nothing shows the controls again once the film is on its way out.
- **Nothing travels on hover.** The light and the label are at the next button at once. Gliding looked slow.
- **One frame.** Everything stands 40 points from the sides and 24 from the top and the bottom. At 16:9 the bar lies in
  the black edge of a wide film.
- **Edges are targets.** What stands beside the edge of the window takes presses up to it. In full screen the lower
  left corner plays and pauses.
- **Only what was asked for appears.** A key shows what it did and not all controls. A jump with the arrows shows the
  bar without the title.
- **The keys always belong to the film.** Also after a click on a button that is hidden again, and with a title page
  open behind it.
- **Nothing holds up pause.** mpv does one order after another, so it never gets one that waits for a server. The app
  fetches subtitles itself and hands over a file (`timing.rs`).
- **What can't be known is said in words.** Every symbol tells its name and its key after 0.35 s, the next one at once.
- **A wrong click can be undone.** After a jump of more than a minute there is a way back for 30 seconds.

## Why it is built like this

| What people do | What follows |
|---|---|
| They look at the time that is left again and again ([NN/g](https://www.nngroup.com/articles/instructional-video-guidelines/)) | It is always in the bar. A click shows the length |
| They find a scene up to 72 % faster with pictures that come at once, even small ones ([Swift, CHI 2012](https://www.research.autodesk.com/publications/swift-reducing-the-effects-of-latency-in-online-video-scrubbing/)) | The timeline has pictures of every film (`stills.rs`) |
| They press Skip Intro 136 million times a day at Netflix ([Netflix](https://about.netflix.com/news/looking-back-on-the-origin-of-skip-intro-five-years-later)) | It also works by the names of the chapters |
| They turn subtitles on more than ever ([NPR](https://www.npr.org/2025/04/17/nx-s1-5346742/)) | Subtitles and audio are one panel, one click away |
| They misread symbols without words ([NN/g](https://www.nngroup.com/articles/icon-usability/)) | The label comes to the symbol |
| They hit a target that grows as fast as one that was large all along ([McGuffin and Balakrishnan](https://www.dgp.toronto.edu/~ravin/papers/chi2002_expandingtargets.pdf)) | The timeline is thin and grows when pointed at |

## Pictures for the timeline

They come from Seekr if there is a key for it. Otherwise a second mpv makes them from the film: it goes to the nearest
picture that can be decoded by itself and hands on a small copy. It starts when somebody points at the timeline, ends
20 seconds after the last wish, and has a lower priority than all else. It leaves a film alone when

- it is a torrent, which has better things to fetch,
- it comes from a link and less than 20 seconds of it are loaded,
- opening it took more than 12 seconds, or a picture more than 5.

HDR is turned into the colours of an ordinary screen here, as mpv would cut what is bright. Films with Dolby Vision
profile 5 have no pictures, because their colours are only known to the main player.
