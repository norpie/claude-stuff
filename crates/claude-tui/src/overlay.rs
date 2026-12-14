//! What covers the session screen: at most one overlay, over at most one full view.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use tuidom_ui::{Signal, batch, effect, state, untracked};

use crate::git_ui::GitScreen;
use crate::hubs_ui::HubsScreen;
use crate::inbox_ui::Inbox;
use crate::locks_ui::LocksScreen;
use crate::notices_ui::NoticesScreen;
use crate::projects_ui::Projects;
use crate::queue_ui::Queue;
use crate::session_ui::Session;
use crate::start_ui::Starter;
use crate::usage_ui::UsageScreen;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Questions,
    Review,
    Notifications,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Overlay {
    #[default]
    None,
    Start,
    Drawer(Tab),
}

/// What fills the screen. `Home` is the session screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FullView {
    #[default]
    Home,
    Git,
    Usage,
    Projects,
    Hubs,
    Locks,
    Keys,
}

/// Every screen that covers the session screen, with the signals that say which is open.
#[derive(Clone)]
pub struct Layers {
    pub starter: Starter,
    pub inbox: Inbox,
    pub queue: Queue,
    pub notices: NoticesScreen,
    pub git: GitScreen,
    pub usage: UsageScreen,
    pub hubs: HubsScreen,
    pub projects: Projects,
    pub session: Session,
    pub locks: LocksScreen,
    pub keys: Signal<bool>,
    /// Set around a close that goes back to the view beneath; any other close of an overlay
    /// (it acted: showed a session, started one) takes the views with it.
    back: Arc<AtomicBool>,
}

impl Layers {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        starter: Starter,
        inbox: Inbox,
        queue: Queue,
        notices: NoticesScreen,
        git: GitScreen,
        usage: UsageScreen,
        hubs: HubsScreen,
        projects: Projects,
        locks: LocksScreen,
        session: Session,
    ) -> Layers {
        let layers = Layers {
            starter,
            inbox,
            queue,
            notices,
            git,
            usage,
            hubs,
            projects,
            session,
            locks,
            keys: state(false),
            back: Arc::new(AtomicBool::new(false)),
        };
        let seen = Arc::new(Mutex::new(Overlay::None));
        let watch = layers.clone();
        effect(move || {
            let now = watch.overlay();
            let back = watch.back.swap(false, Ordering::SeqCst);
            let was = std::mem::replace(&mut *seen.lock().unwrap_or_else(|e| e.into_inner()), now);
            if was != Overlay::None && was != Overlay::Start && now == Overlay::None && !back {
                watch.close_views();
            }
        });
        let started = layers.starter.started;
        let home = layers.clone();
        effect(move || {
            if started.get() > 0 {
                untracked(|| home.close_views());
            }
        });
        layers
    }

    /// The open overlay (tracked).
    pub fn overlay(&self) -> Overlay {
        if self.starter.is_open() {
            Overlay::Start
        } else if self.inbox.is_open() {
            Overlay::Drawer(Tab::Questions)
        } else if self.queue.is_open() {
            Overlay::Drawer(Tab::Review)
        } else if self.notices.is_open() {
            Overlay::Drawer(Tab::Notifications)
        } else {
            Overlay::None
        }
    }

    /// The open full view (tracked); it may be under an overlay.
    pub fn view(&self) -> FullView {
        if self.git.is_open() {
            FullView::Git
        } else if self.projects.is_open() {
            FullView::Projects
        } else if self.usage.is_open() {
            FullView::Usage
        } else if self.hubs.is_open() {
            FullView::Hubs
        } else if self.locks.is_open() {
            FullView::Locks
        } else if self.keys.get() {
            FullView::Keys
        } else {
            FullView::Home
        }
    }

    /// Nothing covers the session screen.
    pub fn at_home(&self) -> bool {
        self.overlay() == Overlay::None && self.view() == FullView::Home
    }

    /// Runs `f`, a close that goes back to what is beneath the overlay.
    pub fn closing_back(&self, f: impl FnOnce()) {
        let before = untracked(|| self.overlay());
        if before == Overlay::None {
            f();
            return;
        }
        self.back.store(true, Ordering::SeqCst);
        f();
        if untracked(|| self.overlay()) == before {
            self.back.store(false, Ordering::SeqCst);
        }
    }

    fn close_overlays(&self) {
        self.inbox.open.set(false);
        self.queue.open.set(false);
        self.notices.open.set(false);
        self.starter.hide();
    }

    fn close_views(&self) {
        self.git.open.set(false);
        self.usage.open.set(false);
        self.hubs.open.set(false);
        self.projects.open.set(false);
        self.locks.open.set(false);
        self.keys.set(false);
    }

    /// Opens `overlay` in place of any other, leaving the full view beneath it open.
    pub fn open_overlay(&self, overlay: Overlay) {
        if overlay == Overlay::None {
            return self.close_overlay();
        }
        batch(|| {
            self.close_overlays();
            match overlay {
                Overlay::Start => self.starter.begin(),
                Overlay::Drawer(Tab::Questions) => self.inbox.show(),
                Overlay::Drawer(Tab::Review) => self.queue.show(),
                Overlay::Drawer(Tab::Notifications) => self.notices.show(),
                Overlay::None => {}
            }
        });
    }

    /// Closes the overlay; the full view under it shows again.
    pub fn close_overlay(&self) {
        self.closing_back(|| batch(|| self.close_overlays()));
    }

    /// Closes every overlay and view, then opens `view`.
    pub fn open_view(&self, view: FullView) {
        let git = match view {
            FullView::Git => match self.session.git_target() {
                Some(target) => Some(target),
                None => return,
            },
            _ => None,
        };
        if untracked(|| self.overlay()) != Overlay::None {
            self.back.store(true, Ordering::SeqCst);
        }
        batch(|| {
            self.close_overlays();
            self.close_views();
            match view {
                FullView::Home => {}
                FullView::Git => {
                    if let Some((hub, session, agent)) = &git {
                        self.git.show(hub, session, agent.clone());
                    }
                }
                FullView::Usage => self.usage.show(),
                FullView::Projects => self.projects.show(),
                FullView::Hubs => self.hubs.show(),
                FullView::Locks => self.locks.show(),
                FullView::Keys => self.keys.set(true),
            }
        });
    }

    /// Closes everything over the session screen.
    pub fn home(&self) {
        self.open_view(FullView::Home);
    }
}
