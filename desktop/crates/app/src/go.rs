//! Where somebody wants to go. Views tell the store, the window hears of it there.

use crate::bin::Throw;
use crate::playlists::Naming;
use crate::shelf::Entry;
use gpui::SharedString;
use polarity_backend::backend::Backend;
use polarity_backend::catalog::List;
use polarity_backend::downloads::Download;
use polarity_backend::files;
use polarity_backend::library::Progress;
use polarity_backend::party::Media;
use polarity_backend::sources::{Source, Stream};
use polarity_backend::title::{Meta, Person, Title};
use std::path::Path;
use std::rc::Rc;
use uiui::Zoom;

#[derive(Clone, Debug)]
pub enum Go {
    /// To what there is to know about a title, out of the card that was pressed.
    Title(Rc<Title>, Zoom),
    /// To who somebody is that made it, out of their picture.
    Person(Rc<Person>, Zoom),
    /// To what can be done with the title of a card.
    Menu(Entry, gpui::Point<gpui::Pixels>),
    /// To the question whether a download may go away.
    Drop(Download),
    /// Straight to its sources.
    Play(Rc<Title>),
    /// To a film or an episode that is on this computer.
    Downloaded(Rc<Title>, Rc<Download>),
    /// On with something that was begun.
    Resume(Rc<Title>, Rc<Progress>),
    /// To all of a list.
    List { title: SharedString, list: List },
    /// To the categories of the page that is seen.
    Categories,
    /// To what the user keeps, or has seen.
    Library(crate::library_page::Part),
    /// To the name of a list the user makes or has.
    Name(Naming),
    /// To the bin, with something the user may want to take away.
    Throw(Rc<Throw>),
    /// To a source somebody chose.
    Watch(Rc<Watch>),
    /// To the place where add-ons are added.
    Addons,
    /// To who is in the watch party.
    Party,
    /// To what the others in the watch party see.
    Together(Media),
}

impl Watch {
    /// Goes on from the file something was left in, or from one that was downloaded since. `None` if
    /// nobody knows which one that was.
    pub fn resume(title: Rc<Title>, progress: &Progress, backend: &Backend) -> Option<Self> {
        if let Some(path) = files::path_of(&title.id) {
            return Some(Self { from: Some(progress.position), ..Self::file(path) });
        }
        let own = backend.downloaded(&progress.video_id);
        let source = own.or_else(|| Source::remembered(progress.stream.clone()?))?;
        Some(Self {
            id: progress.meta_id.clone(),
            meta: None,
            video: progress.video_id.clone(),
            season: progress.season,
            episode: progress.episode,
            episode_title: progress.episode_title.clone(),
            source,
            from: Some(progress.position),
            is_fleeting: false,
            is_link: false,
            title,
        })
    }

    /// What was made to make somebody want to see a title.
    pub fn trailer(title: Rc<Title>, id: String, url: String) -> Self {
        Self {
            video: format!("{id} trailer"),
            id,
            meta: None,
            season: None,
            episode: None,
            episode_title: None,
            source: Source { stream: Stream { url: Some(url), ..Stream::default() }, ..Source::default() },
            from: None,
            is_fleeting: true,
            is_link: false,
            title,
        }
    }

    /// What somebody gave the address of in a watch party.
    pub fn link(media: &Media) -> Option<Self> {
        let url = media.url.clone()?;
        let name = media.label.clone().unwrap_or_default();
        let title = Title { id: media.id.clone(), name, wide: Vec::new(), ..Title::of_file(Path::new("")) };
        Some(Self { video: media.video.clone(), is_link: true, ..Self::trailer(Rc::new(title), media.id.clone(), url) })
    }

    /// A picture of the episode, if there is one.
    pub fn still(&self) -> Option<&str> {
        let videos = &self.meta.as_ref()?.videos;
        videos.iter().find(|video| video.id == self.video)?.thumbnail.as_deref()
    }

    /// Whether the same can be played from somewhere else.
    pub fn has_sources(&self) -> bool {
        !self.is_fleeting && !self.title.is_file()
    }

    /// Something that was downloaded, from where it was left. `None` if it is not there any more.
    pub fn downloaded(title: Rc<Title>, download: &Download, backend: &Backend) -> Option<Self> {
        Some(Self {
            source: backend.downloaded(&download.id)?,
            from: backend.left_at(&download.meta_id, &download.id),
            id: download.meta_id.clone(),
            meta: None,
            video: download.id.clone(),
            season: download.season,
            episode: download.episode,
            episode_title: download.episode_title.clone(),
            is_fleeting: false,
            is_link: false,
            title,
        })
    }

    /// A film on this computer.
    pub fn file(path: &Path) -> Self {
        let title = Title::of_file(path);
        Self {
            id: title.id.clone(),
            meta: None,
            video: title.id.clone(),
            season: None,
            episode: None,
            episode_title: None,
            source: Source::of_file(path.to_owned()),
            from: None,
            is_fleeting: false,
            is_link: false,
            title: Rc::new(title),
        }
    }
}

/// What is played, and from where.
#[derive(Clone, Debug)]
pub struct Watch {
    pub title: Rc<Title>,
    /// What the title is kept by.
    pub id: String,
    pub meta: Option<Rc<Meta>>,
    pub video: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub episode_title: Option<String>,
    pub source: Source,
    /// Where to begin, in seconds.
    pub from: Option<f64>,
    /// Nobody goes on with it, and it has no episodes, subtitles or other sources.
    pub is_fleeting: bool,
    /// It is an address from a watch party.
    pub is_link: bool,
}
