//! Failures and short news as toasts, from code that runs outside the view.

use tuidom_components::{Toast, ToasterHandle, Tone, use_toaster};
use tuidom_ui::{Signal, View, component, state, untracked, view};

/// A handle to the app's toaster, filled in once the view under it is mounted.
#[derive(Clone, Copy)]
pub struct Toasts {
    handle: Signal<Option<ToasterHandle>>,
}

impl Toasts {
    pub fn new() -> Toasts {
        Toasts {
            handle: state(None),
        }
    }

    /// Where [`ToastsFill`] puts the toaster's handle.
    pub fn slot(&self) -> Signal<Option<ToasterHandle>> {
        self.handle
    }

    pub fn fail(&self, title: &str, description: &str) {
        self.show(title, description, Tone::Destructive);
    }

    pub fn info(&self, title: &str) {
        self.show(title, "", Tone::default());
    }

    /// News with a title and a line under it, in the default tone.
    pub fn notice(&self, title: &str, description: &str) {
        self.show(title, description, Tone::default());
    }

    fn show(&self, title: &str, description: &str, tone: Tone) {
        let toast = Toast {
            title: title.to_string(),
            description: description.to_string(),
            tone,
        };
        // `show` reads a counter: inside an effect that would make the effect depend on it.
        untracked(|| {
            if let Some(handle) = self.handle.get() {
                handle.show(toast);
            }
        });
    }
}

impl Default for Toasts {
    fn default() -> Self {
        Self::new()
    }
}

/// Hands the toaster above it to `into`.
#[component]
pub fn ToastsFill(into: Signal<Option<ToasterHandle>>) -> View {
    let toaster = use_toaster();
    into.update(|slot| *slot = toaster);
    view! { box {} }
}
