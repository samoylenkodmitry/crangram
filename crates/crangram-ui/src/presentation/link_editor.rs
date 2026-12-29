//! Preview choices belong to one draft. An edit must leave the draft alone.

use std::{cell::RefCell, collections::HashMap};

use coroflow::{MutableStateFlow, StateFlow};
use crangram_client::{LinkPreview, PreviewLayout, PreviewSize, client::DraftTarget};

#[derive(Clone, PartialEq, Eq, Default)]
pub(crate) struct PreviewOptions {
    pub(crate) links: Vec<String>,
    pub(crate) choice: LinkPreview,
}

impl PreviewOptions {
    pub(crate) fn selected(&self) -> Option<(&str, PreviewLayout)> {
        match &self.choice {
            LinkPreview::Selected { url, layout } => Some((url, *layout)),
            _ => self
                .links
                .first()
                .map(|link| (link.as_str(), PreviewLayout::default())),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ComposerTarget {
    pub(crate) draft: DraftTarget,
    pub(crate) edit: Option<i64>,
}

pub(crate) struct LinkEditor {
    current: MutableStateFlow<PreviewOptions>,
    target: RefCell<Option<ComposerTarget>>,
    choices: RefCell<HashMap<ComposerTarget, LinkPreview>>,
}

impl LinkEditor {
    pub(crate) fn new() -> Self {
        Self {
            current: MutableStateFlow::new(PreviewOptions::default()),
            target: RefCell::new(None),
            choices: RefCell::default(),
        }
    }

    pub(crate) fn options(&self) -> StateFlow<PreviewOptions> {
        self.current.as_state_flow()
    }

    pub(crate) fn on_input(
        &self,
        target: ComposerTarget,
        links: Vec<String>,
        initial: LinkPreview,
    ) {
        self.target.replace(Some(target));
        let choice = self
            .choices
            .borrow()
            .get(&target)
            .cloned()
            .unwrap_or(initial)
            .for_links(&links);
        if links.is_empty() {
            self.choices.borrow_mut().remove(&target);
        } else if choice != LinkPreview::Automatic || self.choices.borrow().contains_key(&target) {
            self.choices.borrow_mut().insert(target, choice.clone());
        }
        self.current.set(PreviewOptions { links, choice });
    }

    pub(crate) fn choice(&self, target: ComposerTarget) -> LinkPreview {
        self.choices
            .borrow()
            .get(&target)
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn cancel_edit(&self) {
        if let Some(target) = self.target.borrow().filter(|key| key.edit.is_some()) {
            self.clear(target);
        }
    }

    pub(crate) fn clear(&self, target: ComposerTarget) {
        self.choices.borrow_mut().remove(&target);
        if *self.target.borrow() == Some(target) {
            self.current.set(PreviewOptions::default());
        }
    }

    pub(crate) fn on_visible(&self, show: bool) {
        self.change(if show {
            LinkPreview::Automatic
        } else {
            LinkPreview::Hidden
        });
    }

    pub(crate) fn on_select(&self, url: String) {
        let state = self.current.value();
        if let Some((_, layout)) = state.selected() {
            self.change(LinkPreview::Selected { url, layout });
        }
    }

    pub(crate) fn on_size(&self, size: PreviewSize) {
        self.layout(|layout| layout.size = size);
    }

    pub(crate) fn on_position(&self, above: bool) {
        self.layout(|layout| layout.above = above);
    }

    fn layout(&self, change: impl FnOnce(&mut PreviewLayout)) {
        let state = self.current.value();
        if let Some((url, mut layout)) = state.selected() {
            change(&mut layout);
            self.change(LinkPreview::Selected {
                url: url.to_owned(),
                layout,
            });
        }
    }

    fn change(&self, choice: LinkPreview) {
        let Some(target) = *self.target.borrow() else {
            return;
        };
        let links = self.current.value().links;
        let choice = choice.for_links(&links);
        self.choices.borrow_mut().insert(target, choice.clone());
        self.current.set(PreviewOptions { links, choice });
    }
}
