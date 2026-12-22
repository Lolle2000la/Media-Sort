pub(crate) mod tree;

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc;

use media_sort_core::models::{FolderNode, PinnedFolder};
use media_sort_core::natural_sort::NaturalCollator;

#[derive(Debug, Clone, Copy, Default)]
pub struct FolderScrollState {
    /// Current vertical scroll offset in pixels.
    pub offset_y: f32,
    /// Height of the visible viewport in pixels.
    pub viewport_height: f32,
    /// Height of the scrollable content in pixels.
    pub content_height: f32,
}

pub struct FolderState {
    pub current_folder: Option<PathBuf>,
    pub folder_tree: Vec<FolderNode>,
    pub pinned_folders: Vec<PinnedFolder>,
    pub selected_folder: Option<PathBuf>,
    pub(crate) selected_folder_idx: Option<usize>,
    pub dragging_folder_divider: bool,
    pub dragging_pinned_folder: Option<PathBuf>,
    pub hovered_pinned_folder: Option<PathBuf>,
    pub folder_tree_receiver: Option<mpsc::Receiver<Vec<FolderNode>>>,
    /// A watcher event arrived while the folder tree was rebuilding in the
    /// background; start another rebuild once the in-flight one lands.
    pub(crate) tree_refresh_pending: bool,
    pub(crate) visible_folders_cache: Vec<PathBuf>,
    pub scroll: FolderScrollState,
    /// OS-locale ICU4X collator for natural folder-name ordering, shared with
    /// the media grid. Fixed for the app lifetime (resolved at startup from
    /// the OS locale; unaffected by the UI language setting).
    pub(crate) natural_collator: Arc<NaturalCollator>,
}

impl Default for FolderState {
    fn default() -> Self {
        Self {
            current_folder: None,
            folder_tree: Vec::new(),
            pinned_folders: Vec::new(),
            selected_folder: None,
            selected_folder_idx: None,
            dragging_folder_divider: false,
            dragging_pinned_folder: None,
            hovered_pinned_folder: None,
            folder_tree_receiver: None,
            tree_refresh_pending: false,
            visible_folders_cache: Vec::new(),
            scroll: FolderScrollState::default(),
            natural_collator: super::shared_natural_collator(),
        }
    }
}

impl fmt::Debug for FolderState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FolderState")
            .field("current_folder", &self.current_folder)
            .field("folder_tree_len", &self.folder_tree.len())
            .field("pinned_folders_len", &self.pinned_folders.len())
            .field("selected_folder", &self.selected_folder)
            .field("selected_folder_idx", &self.selected_folder_idx)
            .field("dragging_folder_divider", &self.dragging_folder_divider)
            .field("dragging_pinned_folder", &self.dragging_pinned_folder)
            .field("hovered_pinned_folder", &self.hovered_pinned_folder)
            .field("folder_tree_receiver", &self.folder_tree_receiver.is_some())
            .field(
                "visible_folders_cache_len",
                &self.visible_folders_cache.len(),
            )
            .field("scroll", &self.scroll)
            .finish()
    }
}

impl FolderState {
    pub fn invalidate_visible_folders_cache(&mut self) {
        self.visible_folders_cache.clear();
    }

    pub fn collect_visible_folders(&mut self) -> Vec<PathBuf> {
        if self.visible_folders_cache.is_empty() && !self.folder_tree.is_empty() {
            let mut list = Vec::new();
            tree::collect_visible_folders_recursive(&self.folder_tree, &mut list);
            self.visible_folders_cache = list;
        }
        self.visible_folders_cache.clone()
    }

    pub fn set_selected(&mut self, path: PathBuf, idx: usize) {
        self.selected_folder = Some(path.clone());
        let visible = self.collect_visible_folders();
        if let Some(pos) = visible.iter().position(|p| p == &path) {
            self.selected_folder_idx = Some(pos);
        } else {
            self.selected_folder_idx = Some(idx);
        }
    }

    pub(crate) fn sync_selected_idx(&mut self) {
        if let Some(ref path) = self.selected_folder.clone() {
            let visible = self.collect_visible_folders();
            if let Some(old_idx) = self.selected_folder_idx {
                self.selected_folder_idx = visible
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| *p == path)
                    .min_by_key(|(i, _)| i.abs_diff(old_idx))
                    .map(|(i, _)| i);
            } else {
                self.selected_folder_idx = visible.iter().position(|p| p == path);
            }
        }
        if self.selected_folder.is_none() || self.selected_folder_idx.is_none() {
            let visible = self.collect_visible_folders();
            if let Some(first) = visible.into_iter().next() {
                self.selected_folder = Some(first);
                self.selected_folder_idx = Some(0);
            }
        }
    }

    pub fn select_below(&mut self) {
        let visible = self.collect_visible_folders();
        if visible.is_empty() {
            return;
        }
        let current_idx = self.selected_folder_idx.or_else(|| {
            self.selected_folder
                .as_ref()
                .and_then(|f| visible.iter().position(|p| p == f))
        });
        let next = current_idx.map(|i| i + 1).unwrap_or(0);
        if next < visible.len() {
            self.selected_folder = Some(visible[next].clone());
            self.selected_folder_idx = Some(next);
        }
    }

    pub fn select_above(&mut self) {
        let visible = self.collect_visible_folders();
        if visible.is_empty() {
            return;
        }
        let current_idx = self.selected_folder_idx.or_else(|| {
            self.selected_folder
                .as_ref()
                .and_then(|f| visible.iter().position(|p| p == f))
        });
        if let Some(idx) = current_idx
            && idx > 0
        {
            self.selected_folder = Some(visible[idx - 1].clone());
            self.selected_folder_idx = Some(idx - 1);
        }
    }

    pub fn expand_selected(&mut self) {
        let Some(selected) = self.selected_folder.clone() else {
            return;
        };
        if let Some(expanded) = tree::find_node_expanded(&self.folder_tree, &selected) {
            if expanded {
                if let Some(first_child_path) =
                    tree::first_visible_child(&self.folder_tree, &selected)
                {
                    let visible = self.collect_visible_folders();
                    let idx = self.selected_folder_idx.unwrap_or(0);
                    if let Some(child_idx) = visible
                        .iter()
                        .enumerate()
                        .skip(idx + 1)
                        .find(|(_, p)| *p == &first_child_path)
                        .map(|(i, _)| i)
                    {
                        self.selected_folder = Some(first_child_path);
                        self.selected_folder_idx = Some(child_idx);
                        return;
                    }
                }
            } else {
                tree::set_expand_recursive(
                    &mut self.folder_tree,
                    &selected,
                    true,
                    self.current_folder.as_deref(),
                    &self.natural_collator,
                );
                self.invalidate_visible_folders_cache();
            }
        }
        self.sync_selected_idx();
    }

    pub fn collapse_selected(&mut self) {
        let Some(selected) = self.selected_folder.clone() else {
            return;
        };
        if let Some(expanded) = tree::find_node_expanded(&self.folder_tree, &selected) {
            if expanded {
                tree::set_expand_recursive(
                    &mut self.folder_tree,
                    &selected,
                    false,
                    self.current_folder.as_deref(),
                    &self.natural_collator,
                );
                self.invalidate_visible_folders_cache();
            } else if let Some(parent) = selected.parent()
                && tree::find_node_expanded(&self.folder_tree, parent).is_some()
            {
                let visible = self.collect_visible_folders();
                if let Some(old_idx) = self.selected_folder_idx
                    && let Some(i) = visible[..old_idx.min(visible.len())]
                        .iter()
                        .rposition(|p| *p == parent)
                {
                    self.selected_folder = Some(parent.to_path_buf());
                    self.selected_folder_idx = Some(i);
                    return;
                }
                if let Some(pos) = visible.iter().position(|p| *p == parent) {
                    self.selected_folder = Some(parent.to_path_buf());
                    self.selected_folder_idx = Some(pos);
                }
            }
        }
        self.sync_selected_idx();
    }
}
