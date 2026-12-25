use std::{
    collections::{
        HashMap,
        hash_map::Entry::{Occupied, Vacant},
    },
    sync::Arc,
};

use crate::{ManagedTorrentShared, Session, session::TorrentId, torrent_state::TorrentMetadata};

#[derive(Clone)]
pub struct UpnpServerSessionAdapter {
    session: Arc<Session>,
}

use anyhow::Context;
use buffers::ByteBufOwned;
use itertools::Itertools;
use librqbit_core::torrent_metainfo::ValidatedTorrentMetaV1Info;
use tracing::{debug, trace, warn};
use upnp_serve::{
    UpnpServer, UpnpServerOptions,
    services::content_directory::{
        ContentDirectoryBrowseProvider,
        browse::response::{Container, Item, ItemOrContainer},
    },
};

#[derive(Debug, PartialEq, Eq)]
struct TorrentFileTreeNode {
    title: String,
    // must be set for all nodes except the root node.
    parent_id: Option<usize>,
    children: Vec<usize>,

    real_torrent_file_id: Option<usize>,
}

fn encode_id(local_id: usize, torrent_id: usize) -> usize {
    (local_id << 16) | (torrent_id + 1)
}

fn decode_id(id: usize) -> anyhow::Result<(usize, usize)> {
    let torrent_id = id & 0xffff;
    if torrent_id == 0 {
        anyhow::bail!("invalid id")
    }
    let torrent_id = torrent_id - 1;
    Ok((id >> 16, torrent_id))
}

impl TorrentFileTreeNode {
    fn as_item_or_container(
        &self,
        id: usize,
        http_host: &str,
        torrent: &ManagedTorrentShared,
        metadata: &TorrentMetadata,
    ) -> ItemOrContainer {
        let encoded_id = encode_id(id, torrent.id);
        let encoded_parent_id = self.parent_id.map(|p| encode_id(p, torrent.id));
        match self.real_torrent_file_id {
            Some(fid) => {
                let fi = &metadata.file_infos[fid];
                let filename = &fi.relative_filename;
                // Torrent path joined with "/"
                let last_url_bit = metadata
                    .info
                    .iter_file_details()
                    .nth(fid)
                    .map(|fd| fd.filename.to_vec())
                    .map(|components| {
                        components
                            .into_iter()
                            .map(|c| urlencoding::encode(&c).into_owned())
                            .join("/")
                    })
                    .unwrap_or_else(|| self.title.clone());
                ItemOrContainer::Item(Item {
                    id: encoded_id,
                    parent_id: encoded_parent_id.unwrap_or_default(),
                    title: self.title.clone(),
                    mime_type: mime_guess::from_path(filename).first(),
                    url: format!(
                        "http://{}/torrents/{}/stream/{}/{}",
                        http_host, torrent.id, fid, last_url_bit
                    ),
                    size: fi.len,
                })
            }
            None => ItemOrContainer::Container(Container {
                id: encoded_id,
                parent_id: Some(encoded_parent_id.unwrap_or_default()),
                title: self.title.clone(),
                children_count: Some(self.children.len()),
            }),
        }
    }
}

struct TorrentFileTree {
    // root id is 0
    nodes: Vec<TorrentFileTreeNode>,
}

fn is_single_file_at_root(info: &ValidatedTorrentMetaV1Info<ByteBufOwned>) -> bool {
    info.iter_file_details()
        .flat_map(move |fd| fd.filename.iter_components())
        .nth(1)
        .is_none()
}

impl TorrentFileTree {
    fn build(
        torent_id: TorrentId,
        info: &ValidatedTorrentMetaV1Info<ByteBufOwned>,
    ) -> anyhow::Result<Self> {
        if is_single_file_at_root(info) {
            let filename = info
                .iter_file_details()
                .next()
                .unwrap()
                .filename
                .iter_components()
                .last()
                .unwrap();
            let root_node = TorrentFileTreeNode {
                title: filename.into_owned(),
                parent_id: None,
                children: vec![],
                real_torrent_file_id: Some(0),
            };
            return Ok(TorrentFileTree {
                nodes: vec![root_node],
            });
        }

        let root_node = TorrentFileTreeNode {
            title: info
                .name_or_else(|| format!("torrent {torent_id}"))
                .into_owned(),
            parent_id: None,
            children: vec![],
            real_torrent_file_id: None,
        };

        let mut tree = TorrentFileTree {
            nodes: vec![root_node],
        };

        let mut name_cache = HashMap::new();

        for (fid, fd) in info.iter_file_details().enumerate() {
            let components = fd.filename.to_vec();
            let mut parent_id = 0;
            let mut it = components.iter().peekable();
            while let Some(component) = it.next() {
                let is_last = it.peek().is_none();
                if is_last {
                    let current_id = tree.nodes.len();
                    let node = TorrentFileTreeNode {
                        title: component.clone(),
                        parent_id: Some(parent_id),
                        children: vec![],
                        real_torrent_file_id: Some(fid),
                    };
                    tree.nodes.push(node);
                    tree.nodes[parent_id].children.push(current_id);
                    break;
                }

                parent_id = match name_cache.entry((parent_id, component.clone())) {
                    Occupied(occ) => *occ.get(),
                    Vacant(vac) => {
                        let id = tree.nodes.len();
                        let node = TorrentFileTreeNode {
                            title: component.clone(),
                            parent_id: Some(parent_id),
                            children: vec![],
                            real_torrent_file_id: None,
                        };
                        tree.nodes.push(node);
                        tree.nodes[parent_id].children.push(id);
                        vac.insert(id);
                        id
                    }
                };
            }
        }

        Ok(tree)
    }
}

impl UpnpServerSessionAdapter {
    fn build_root(&self, hostname: &str) -> Vec<ItemOrContainer> {
        let mut all = self
            .session
            .with_torrents(|torrents| torrents.map(|(_, t)| t.clone()).collect_vec());

        all.sort_unstable_by_key(|t| t.id());

        all.iter()
            .filter_map(|t| {
                let real_id = t.id();
                let upnp_id = real_id + 1;
                let metadata = t.metadata.load();
                let metadata = match metadata.as_ref() {
                    Some(r) => r,
                    None => return None,
                };

                if is_single_file_at_root(&metadata.info) {
                    // Just add the file directly
                    let rf = &metadata.file_infos[0].relative_filename;
                    let title = rf.file_name()?.to_str()?.to_owned();
                    Some(
                        TorrentFileTreeNode {
                            title,
                            parent_id: None,
                            children: vec![],
                            real_torrent_file_id: Some(0),
                        }
                        .as_item_or_container(
                            0,
                            hostname,
                            t.shared(),
                            metadata,
                        ),
                    )
                } else {
                    let title = metadata
                        .info
                        .name_or_else(|| format!("torrent {real_id}"))
                        .into_owned();

                    // Create a folder
                    Some(ItemOrContainer::Container(Container {
                        id: upnp_id,
                        parent_id: Some(0),
                        title,
                        children_count: None,
                    }))
                }
            })
            .collect_vec()
    }

    fn build_impl(
        &self,
        object_id: usize,
        http_hostname: &str,
        metadata: bool,
    ) -> Vec<ItemOrContainer> {
        if object_id == 0 {
            let root = self.build_root(http_hostname);
            if metadata {
                return vec![ItemOrContainer::Container(Container {
                    id: 0,
                    parent_id: None,
                    children_count: Some(root.len()),
                    title: "root".to_owned(),
                })];
            }
            return root;
        }

        let (node_id, torrent_id) = match decode_id(object_id) {
            Ok((node_id, torrent_id)) => (node_id, torrent_id),
            Err(_) => {
                debug!(id=?object_id, "invalid id");
                return vec![];
            }
        };
        trace!(object_id, node_id, torrent_id);

        let torrent = match self.session.get(torrent_id.into()) {
            Some(t) => t,
            None => {
                warn!(torrent_id, "no such torrent");
                return vec![];
            }
        };

        let t_metadata = torrent.metadata.load();
        let t_metadata = match t_metadata.as_ref() {
            Some(r) => r,
            None => return vec![],
        };

        let tree = match TorrentFileTree::build(torrent.id(), &t_metadata.info) {
            Ok(tree) => tree,
            Err(e) => {
                warn!(object_id, error=?e, "error building torrent file tree");
                return vec![];
            }
        };

        let node = match tree.nodes.get(node_id) {
            Some(n) => n,
            None => {
                warn!(torrent_id, node_id, "no such internal ID in torrent");
                return vec![];
            }
        };

        trace!(node_id, torrent_id, ?node);

        let mut result = Vec::new();

        if node.real_torrent_file_id.is_some() || metadata {
            result.push(node.as_item_or_container(
                node_id,
                http_hostname,
                torrent.shared(),
                t_metadata,
            ))
        } else {
            for (child_node_id, child_node) in node
                .children
                .iter()
                .filter_map(|id| Some((*id, tree.nodes.get(*id)?)))
            {
                result.push(child_node.as_item_or_container(
                    child_node_id,
                    http_hostname,
                    torrent.shared(),
                    t_metadata,
                ));
            }
        };

        result
    }
}

impl ContentDirectoryBrowseProvider for UpnpServerSessionAdapter {
    fn browse_direct_children(
        &self,
        object_id: usize,
        http_hostname: &str,
    ) -> Vec<ItemOrContainer> {
        self.build_impl(object_id, http_hostname, false)
    }

    fn browse_metadata(&self, object_id: usize, http_hostname: &str) -> Vec<ItemOrContainer> {
        self.build_impl(object_id, http_hostname, true)
    }
}

impl Session {
    pub async fn make_upnp_adapter(
        self: &Arc<Self>,
        friendly_name: String,
        http_listen_port: u16,
    ) -> anyhow::Result<UpnpServer> {
        UpnpServer::new(UpnpServerOptions {
            friendly_name,
            http_listen_port,
            http_prefix: "/upnp".to_owned(),
            browse_provider: Box::new(UpnpServerSessionAdapter {
                session: self.clone(),
            }),
            cancellation_token: self.cancellation_token().child_token(),
        })
        .await
        .context("error creating upnp adapter")
    }
}
