use std::{fmt, sync::Arc};

/// Framework-agnostic callback used by background worker threads to wake up the
/// UI event loop when new channel events are ready.
#[derive(Clone, Default)]
pub struct UiNotifier {
    callback: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl UiNotifier {
    pub fn new(callback: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            callback: Some(Arc::new(callback)),
        }
    }

    #[allow(dead_code)]
    pub fn noop() -> Self {
        Self { callback: None }
    }

    pub fn notify(&self) {
        if let Some(callback) = &self.callback {
            callback();
        }
    }
}

impl fmt::Debug for UiNotifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UiNotifier")
            .field("active", &self.callback.is_some())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn noop_notifier_is_silent() {
        let notifier = UiNotifier::noop();
        notifier.notify();
        UiNotifier::default().notify();
    }

    #[test]
    fn callback_notifier_invokes_shared_closure_across_clones() {
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = Arc::clone(&hits);
        let notifier = UiNotifier::new(move || {
            hits_clone.fetch_add(1, Ordering::SeqCst);
        });
        let cloned = notifier.clone();

        notifier.notify();
        cloned.notify();

        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }
}
