//! Google Cast client: mDNS discovery, CastMessage framing, JSON channels, and session driver.

pub mod discovery;
pub mod frame;
pub mod messages;
pub mod relay;
pub mod session;

pub use discovery::Device;
pub use messages::Load;
pub use relay::{needs_lan_relay, CastMediaTarget, RelayReason};
pub use session::{Command, Event, PlayState, Session, Status};
