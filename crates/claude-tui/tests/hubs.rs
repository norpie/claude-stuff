mod common;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use claude_tui::board::HubStatus;
use claude_tui::hubs;
use tuidom_ui::testing::Harness;
use tuidom_ui::{derived, effect, state, view};

#[tokio::test(flavor = "multi_thread")]
async fn pair_save_load_and_connect() {
    let hub = common::start("testbox").await;
    let dir = tempfile::tempdir().unwrap();

    let client = hubs::pair(dir.path(), &hub.payload().await, "tui@test")
        .await
        .unwrap();
    let hub_id = client.credentials().hub_id.clone();
    assert_eq!(client.credentials().machine, "testbox");
    drop(client);

    let files: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(files, [format!("{hub_id}.json")]);

    let shared = hubs::SharedBoard::new(state(0u64));
    let (mut clients, errors) = hubs::load_all(dir.path(), &shared);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(clients.len(), 1);
    let (id, listed) = shared
        .read(|b| b.hubs().map(|(i, h)| (i.to_string(), h.clone())).next())
        .unwrap();
    assert_eq!(
        (id.as_str(), listed.machine.as_str()),
        (hub_id.as_str(), "testbox")
    );
    assert_eq!(listed.status, HubStatus::Connecting);

    // The saved token logs in: the board reaches connected.
    let sessions = hubs::SharedSessions::new(state(0u64));
    let link = hubs::connect(&shared, &sessions, clients.remove(0));
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let connected = shared.read(|b| {
            b.hubs()
                .any(|(_, h)| matches!(h.status, HubStatus::Connected { .. }))
        });
        if connected {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "never connected: {:?}",
            shared.read(Clone::clone)
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // Reconnecting on demand logs in again.
    link.reconnect();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(shared.read(|b| {
        b.hubs()
            .any(|(_, h)| matches!(h.status, HubStatus::Connected { .. }))
    }));
    link.task.abort();
}

#[tokio::test]
async fn unusable_files_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("broken.json"), "{").unwrap();
    let (found, errors) = hubs::load_credentials(dir.path());
    assert!(found.is_empty());
    assert_eq!(errors.len(), 1);
    assert!(hubs::path_of(dir.path(), "../x").is_err());
}

#[test]
fn writes_from_many_threads_all_reach_the_board() {
    let shared = hubs::SharedBoard::new(state(0u64));
    let threads: Vec<_> = (0..4)
        .map(|t| {
            let shared = shared.clone();
            std::thread::spawn(move || {
                for i in 0..500 {
                    shared.change(|b| b.add_hub(&format!("h{t}-{i}"), "m"));
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    assert_eq!(shared.read(|b| b.hubs().count()), 2000);
}

/// An effect that reads the board through its mutex runs inside `set`, on the writing thread: a
/// writer that set the signal with the mutex still held would wait for itself.
#[tokio::test(flavor = "multi_thread")]
async fn a_screen_reading_the_board_does_not_deadlock_with_writers() {
    let slot: Arc<Mutex<Option<hubs::SharedBoard>>> = Arc::new(Mutex::new(None));
    let given = Arc::clone(&slot);
    let mut h = Harness::new(60, 6, move || {
        let shared = hubs::SharedBoard::new(state(0u64));
        *given.lock().unwrap() = Some(shared.clone());
        let count = derived(move || shared.read(|b| b.hubs().count()));
        // An effect runs inside `set`, on the writer's thread, and reads the board through the mutex.
        effect(move || {
            count.get();
        });
        view! {
            box {
                text(format!("hubs {}", count.get()))
            }
        }
    });
    let shared = slot.lock().unwrap().clone().unwrap();
    let threads: Vec<_> = (0..4)
        .map(|t| {
            let shared = shared.clone();
            std::thread::spawn(move || {
                for i in 0..500 {
                    shared.change(|b| b.add_hub(&format!("h{t}-{i}"), "m"));
                }
            })
        })
        .collect();
    // Frames are drawn, not settled, while the writers run: the board never stops changing.
    let deadline = Instant::now() + Duration::from_secs(60);
    while !threads.iter().all(|t| t.is_finished()) {
        assert!(Instant::now() < deadline, "the writers never finished");
        h.runtime().pump();
        h.runtime().render().unwrap();
    }
    for t in threads {
        t.join().unwrap();
    }
    assert!(h.screen().contains("hubs 2000"), "{}", h.screen());
}

/// An effect outside any scope runs inside `set`, on the writing thread. If the writer still held
/// the board's mutex it would wait on itself when the effect reads the board.
#[test]
fn an_effect_reading_the_board_runs_inside_a_write_without_deadlock() {
    let shared = hubs::SharedBoard::new(state(0u64));
    let count = {
        let shared = shared.clone();
        derived(move || shared.read(|b| b.hubs().count()))
    };
    effect(move || {
        count.get();
    });
    let writer = {
        let shared = shared.clone();
        std::thread::spawn(move || {
            for i in 0..50 {
                shared.change(|b| b.add_hub(&format!("h{i}"), "m"));
            }
        })
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    while !writer.is_finished() {
        assert!(Instant::now() < deadline, "the writer is stuck");
        std::thread::sleep(Duration::from_millis(10));
    }
    writer.join().unwrap();
    assert_eq!(shared.read(|b| b.hubs().count()), 50);
}
