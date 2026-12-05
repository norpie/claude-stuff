mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use claude_tui::{hubs, ui};
use tuidom_ui::testing::Harness;

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Captured {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

/// tuidom warns once per process when a write off the event task runs an effect that belongs to
/// no session inline on the writing thread: the hub tasks write the stores, so none of the
/// screen's effects may be outside the app's scope tree.
#[tokio::test(flavor = "multi_thread")]
async fn hub_writes_run_no_effect_inline_off_the_event_task() {
    let log = Captured::default();
    let writer = log.clone();
    tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::WARN)
        .init();

    let hub = common::start("testbox").await;
    hub.hello("s1", "/work/alpha", "main").await;
    let dir = tempfile::tempdir().unwrap();
    drop(
        hubs::pair(dir.path(), &hub.payload().await, "tui@test")
            .await
            .unwrap(),
    );
    let path = dir.path().to_path_buf();
    let mut h = Harness::new(110, 30, move || ui::root(path));
    let deadline = Instant::now() + Duration::from_secs(30);
    while !h.screen().contains("alpha") {
        assert!(Instant::now() < deadline, "no session:\n{}", h.screen());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    hub.say("s1", "u1", None, "user", "a live row").await;
    // The ticker writes every second.
    tokio::time::sleep(Duration::from_millis(2500)).await;
    h.screen();
    let text = log.text();
    assert!(!text.contains("inline"), "{text}");
    hub.handle.stop().await;
}
