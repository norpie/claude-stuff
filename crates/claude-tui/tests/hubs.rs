mod common;

use std::time::{Duration, Instant};

use claude_tui::board::{Board, HubStatus};
use claude_tui::hubs;
use tuidom_ui::state;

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

    let board = state(Board::default());
    let shared = hubs::SharedBoard::new(board);
    let (mut clients, errors) = hubs::load_all(dir.path(), &shared);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(clients.len(), 1);
    let (id, listed) = board
        .get()
        .hubs()
        .map(|(i, h)| (i.to_string(), h.clone()))
        .next()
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
        let connected = board
            .get()
            .hubs()
            .any(|(_, h)| matches!(h.status, HubStatus::Connected { .. }));
        if connected {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "never connected: {:?}",
            board.get()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // Reconnecting on demand logs in again.
    link.reconnect();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        board
            .get()
            .hubs()
            .any(|(_, h)| matches!(h.status, HubStatus::Connected { .. }))
    );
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
    let board = state(Board::default());
    let shared = hubs::SharedBoard::new(board);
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
    assert_eq!(board.with(|b| b.hubs().count()), 2000);
}
