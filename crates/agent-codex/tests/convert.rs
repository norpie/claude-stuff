use agent_codex::convert::{
    Phase, agent_info, context, item_rows, turn_end_rows, turn_reason, unwrap_shell,
};
use agent_codex::wire::{
    Item, ItemKind, ItemNotification, Model, RateLimits, Thread, TokenUsageNotification, Turn,
    TurnNotification, TurnStatus,
};
use claude_hub::protocol::{Block, ResultImage, Role, Row};
use serde_json::{Value, json};

const DOOR: &str = "codex";

const TURN1: &str = "01a2a089-d2e9-72c2-b5c5-ea614f601711";
const INTERRUPTED: &str = "01a2a08a-348a-79f0-a04e-b4a6ee071f63";
const COMPACTION: &str = "01a2a08a-406d-7fd2-a570-0033c932c151";
const AGENTS_TURN: &str = "01a2a08b-041f-7dc2-ba59-8643bb4f0bf1";
const CHILD: &str = "01a2a08b-20fd-7a01-8bf1-74b314aba38b";
const CHILD_TURN: &str = "01a2a08b-2112-7660-9687-2a4e17cfed73";
const REFUSED: &str = "01a2a08b-3941-7912-bed2-6a9abd82c2a4";
const FAILED: &str = "01a2a08b-4973-72f0-b32a-7255d499fc65";

fn messages(fixture: &str) -> Vec<Value> {
    let path = format!("{}/tests/fixtures/{fixture}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .filter(|l| l["dir"] == "in")
        .map(|mut l| l["msg"].take())
        .collect()
}

/// The rows of a fixture's item and turn notifications, for the main thread or `CHILD`.
fn live_rows(fixture: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    for msg in messages(fixture) {
        let method = msg["method"].as_str().unwrap_or_default();
        let params = msg["params"].clone();
        let agent = (params["threadId"] == CHILD).then_some(CHILD);
        let phase = match method {
            "item/started" => Phase::Started,
            "item/completed" => Phase::Completed,
            "turn/completed" => {
                let n: TurnNotification = serde_json::from_value(params).unwrap();
                rows.extend(turn_end_rows(&n.turn, agent, DOOR));
                continue;
            }
            _ => continue,
        };
        let n: ItemNotification = serde_json::from_value(params).unwrap();
        rows.extend(item_rows(&n.item, &n.turn_id, agent, phase, DOOR));
    }
    rows
}

fn turn_rows(rows: &[Row], turn: &str) -> Vec<Row> {
    let prefix = format!("{turn}/");
    rows.iter()
        .filter(|r| r.uuid.starts_with(&prefix))
        .cloned()
        .collect()
}

fn row(turn: &str, item: &str, at_ms: u64, role: Role, blocks: Vec<Block>) -> Row {
    Row {
        uuid: format!("{turn}/{item}"),
        agent_id: None,
        at_ms,
        role,
        door: DOOR.into(),
        is_meta: false,
        name: None,
        blocks,
    }
}

fn text(text: &str) -> Block {
    Block::Text {
        text: text.into(),
        truncated: false,
    }
}

fn tool_use(id: &str, name: &str, input: Value) -> Block {
    Block::ToolUse {
        id: id.into(),
        name: name.into(),
        input,
    }
}

fn result(id: &str, output: &str, is_error: bool) -> Block {
    Block::ToolResult {
        tool_use_id: id.into(),
        is_error,
        text: output.into(),
        truncated: false,
        images: Vec::new(),
    }
}

fn item(value: Value) -> Item {
    serde_json::from_value(value).unwrap()
}

fn whole(value: Value) -> Vec<Row> {
    item_rows(&item(value), "t", None, Phase::Whole, DOOR)
}

fn only_block(value: Value) -> (Role, Block) {
    let mut rows = whole(value);
    assert_eq!(rows.len(), 1);
    let mut row = rows.remove(0);
    assert_eq!(row.blocks.len(), 1);
    (row.role, row.blocks.remove(0))
}

fn call(value: Value) -> (String, Value, String, bool) {
    let rows = whole(value);
    assert_eq!(rows.len(), 2);
    let Block::ToolUse { name, input, .. } = &rows[0].blocks[0] else {
        panic!("no tool_use: {rows:?}");
    };
    let Block::ToolResult { text, is_error, .. } = &rows[1].blocks[0] else {
        panic!("no tool_result: {rows:?}");
    };
    (name.clone(), input.clone(), text.clone(), *is_error)
}

#[test]
fn the_first_turn_in_full() {
    let user = "01a2a089-db38-7501-92ba-574dfcbcd9ca";
    let command = "exec-fd8d0d70-d87e-4f80-a8dd-4a1448569307";
    let change = "exec-f9bcfee6-5901-479f-be46-e81f9ee63059";
    let done = "msg_002754a13af10939016b2b255d205487d2b5f28740cf9b1dc4";
    let expected = vec![
        row(
            TURN1,
            user,
            1797989718841,
            Role::User,
            vec![text(
                "Run the shell command `touch made-by-shell && ls`. Then create notes.txt \
                 containing the single line 'alpha' with apply_patch. Then reply with the word \
                 done.",
            )],
        ),
        row(
            TURN1,
            command,
            1797989720541,
            Role::Assistant,
            vec![tool_use(
                command,
                "Bash",
                json!({"command": "touch made-by-shell && ls"}),
            )],
        ),
        row(
            TURN1,
            &format!("{command}/result"),
            1797989720688,
            Role::User,
            vec![result(command, "made-by-shell\n", false)],
        ),
        row(
            TURN1,
            change,
            1797989723641,
            Role::Assistant,
            vec![tool_use(
                change,
                "Write",
                json!({"file_path": "/tmp/scratch/notes.txt", "content": "alpha\n"}),
            )],
        ),
        row(
            TURN1,
            &format!("{change}/result"),
            1797989723742,
            Role::User,
            vec![result(change, "", false)],
        ),
        row(
            TURN1,
            done,
            1797989725146,
            Role::Assistant,
            vec![text("done")],
        ),
    ];
    assert_eq!(turn_rows(&live_rows("session.jsonl"), TURN1), expected);
}

#[test]
fn an_edit_an_agent_and_a_refused_command() {
    let rows = live_rows("agents.jsonl");
    let change = "exec-c1bef0ba-dc93-47b4-bb39-abf116c648b1";
    let spawn = "call_f55d5fa821854e37a4668bb24364057b";
    let wait = "call_01cfa049a8be4ba79fc7a84fd5eb9bb0";
    let turn = turn_rows(&rows, AGENTS_TURN);
    let of = |id: &str| -> Vec<Row> {
        let call = format!("{AGENTS_TURN}/{id}");
        turn.iter()
            .filter(|r| r.uuid == call || r.uuid == format!("{call}/result"))
            .cloned()
            .collect()
    };
    assert_eq!(
        of(change),
        vec![
            row(
                AGENTS_TURN,
                change,
                1797989799660,
                Role::Assistant,
                vec![tool_use(
                    change,
                    "Edit",
                    json!({
                        "file_path": "/tmp/scratch/notes.txt",
                        "old_string": "alpha",
                        "new_string": "beta\ngamma",
                    }),
                )],
            ),
            row(
                AGENTS_TURN,
                &format!("{change}/result"),
                1797989799913,
                Role::User,
                vec![result(change, "", false)],
            ),
        ]
    );
    assert_eq!(
        of(spawn),
        vec![
            row(
                AGENTS_TURN,
                spawn,
                1797989802260,
                Role::Assistant,
                vec![tool_use(
                    spawn,
                    "Agent",
                    json!({
                        "description": "run_ls",
                        "subagent_type": "default",
                        "run_in_background": true,
                    }),
                )],
            ),
            row(
                AGENTS_TURN,
                &format!("{spawn}/result"),
                1797989802264,
                Role::User,
                vec![result(spawn, "Async agent launched", false)],
            ),
        ]
    );
    assert_eq!(
        of(wait),
        vec![
            row(
                AGENTS_TURN,
                wait,
                1797989803745,
                Role::Assistant,
                vec![tool_use(wait, "wait", json!({}))],
            ),
            row(
                AGENTS_TURN,
                &format!("{wait}/result"),
                1797989807321,
                Role::User,
                vec![result(wait, "", false)],
            ),
        ]
    );
    // The agent's completion is an item of its own, with no row.
    assert!(!turn.iter().any(|r| r.uuid.contains("subagent-completed")));

    let child = turn_rows(&rows, CHILD_TURN);
    assert_eq!(child.len(), 3);
    assert!(child.iter().all(|r| r.agent_id.as_deref() == Some(CHILD)));
    let ls = "exec-b03b7f33-7e78-4cfc-bd5a-86d9be22d890";
    assert_eq!(
        child[0].blocks,
        vec![tool_use(ls, "Bash", json!({"command": "ls"}))]
    );
    assert_eq!(
        child[1].blocks,
        vec![result(ls, "made-by-shell\nnotes.txt\n", false)]
    );
    assert_eq!(child[2].blocks, vec![text("made-by-shell\nnotes.txt")]);

    let touch = "exec-851e8fe8-03d8-499e-a387-b5d9aa1513dc";
    assert_eq!(
        turn_rows(&rows, REFUSED),
        vec![
            row(
                REFUSED,
                "01a2a08b-3a8f-7961-ae51-98f61a9488b1",
                1797989808784,
                Role::User,
                vec![text(
                    "Run the shell command `touch refused`. If it is refused, just reply: \
                     refused."
                )],
            ),
            row(
                REFUSED,
                "01a2a08b-3e19-7152-945c-4ccf286fdf1c",
                1797989809689,
                Role::User,
                vec![text("Whatever happens, end your reply with the word okay.")],
            ),
            row(
                REFUSED,
                touch,
                1797989811540,
                Role::Assistant,
                vec![tool_use(touch, "Bash", json!({"command": "touch refused"}))],
            ),
            row(
                REFUSED,
                &format!("{touch}/result"),
                1797989811541,
                Role::User,
                vec![result(touch, "Declined", true)],
            ),
            row(
                REFUSED,
                "msg_002754a13af10939016b2b25b479ac87d2a32c29bfa3a04c92",
                1797989812523,
                Role::Assistant,
                vec![text("refused\n")],
            ),
        ]
    );
}

#[test]
fn the_interrupted_failed_and_compaction_turns() {
    let session = live_rows("session.jsonl");
    let command = "exec-4a5cb1c9-3239-48cc-b662-05675d31e1b4";
    assert_eq!(
        turn_rows(&session, INTERRUPTED),
        vec![
            row(
                INTERRUPTED,
                "01a2a08a-3661-7f81-87ad-38af8e6eeb8f",
                1797989742179,
                Role::User,
                vec![text("Run the shell command `sleep 60`, then reply ok.")],
            ),
            row(
                INTERRUPTED,
                "msg_002754a13af10939016b2b256f21ec87d29dadffc7c770c2af",
                1797989743154,
                Role::Assistant,
                vec![text("I’ll run `sleep 60` and reply when it finishes.")],
            ),
            row(
                INTERRUPTED,
                command,
                1797989744552,
                Role::Assistant,
                vec![tool_use(command, "Bash", json!({"command": "sleep 60"}))],
            ),
            row(
                INTERRUPTED,
                &format!("{command}/result"),
                1797989744610,
                Role::User,
                vec![result(command, "Declined", true)],
            ),
            row(
                INTERRUPTED,
                "end",
                1797989744000,
                Role::User,
                vec![text("[Request interrupted by user]")],
            ),
        ]
    );
    assert_eq!(
        turn_rows(&session, COMPACTION),
        vec![row(
            COMPACTION,
            "01a2a08a-4457-7e21-867f-889d6b4bec50",
            1797989745753,
            Role::User,
            vec![text(
                "This session is being continued from a previous conversation"
            )],
        )]
    );

    let agents = live_rows("agents.jsonl");
    let failed = turn_rows(&agents, FAILED);
    assert_eq!(failed.len(), 2);
    assert_eq!(failed[0].blocks, vec![text("hi")]);
    assert_eq!(failed[1].uuid, format!("{FAILED}/end"));
    assert_eq!(failed[1].role, Role::User);
    assert_eq!(
        failed[1].blocks,
        vec![text(
            "<local-command-stderr>The 'no-such-model' model is not supported when using Codex \
             with a ChatGPT account.</local-command-stderr>"
        )]
    );
}

#[test]
fn history_gives_the_rows_sent_live() {
    let turns = messages("session.jsonl")
        .into_iter()
        .find(|m| m["result"]["data"][0]["items"].is_array())
        .unwrap();
    let mut turns: Vec<Turn> = serde_json::from_value(turns["result"]["data"].clone()).unwrap();
    turns.reverse();
    let mut history: Vec<Row> = turns
        .iter()
        .flat_map(|t| {
            t.items
                .iter()
                .flat_map(|i| item_rows(i, &t.id, None, Phase::Whole, "history"))
        })
        .collect();
    let mut live = live_rows("session.jsonl");
    live.retain(|r| !r.uuid.ends_with("/end"));
    for rows in [&mut history, &mut live] {
        for row in rows.iter_mut() {
            row.door.clear();
            row.at_ms = 0;
        }
        rows.sort_by(|a, b| a.uuid.cmp(&b.uuid));
    }
    assert!(!history.is_empty());
    assert_eq!(history, live);
}

#[test]
fn replies_and_usage_are_read() {
    let messages = messages("session.jsonl");
    let reply = |id: u64| {
        messages
            .iter()
            .find(|m| m["id"] == id && m["result"].is_object())
            .unwrap()["result"]
            .clone()
    };
    let models: Vec<Model> = serde_json::from_value(reply(2)["data"].clone()).unwrap();
    assert_eq!(models[0].model, "gpt-6.3-astra");
    assert_eq!(models[0].default_reasoning_effort, "low");
    assert_eq!(
        models[0].supported_reasoning_efforts[1].reasoning_effort,
        "medium"
    );
    let limits: RateLimits = serde_json::from_value(reply(3)["rateLimits"].clone()).unwrap();
    assert_eq!(limits.primary.unwrap().window_duration_mins, Some(300));
    assert_eq!(limits.secondary.unwrap().resets_at, Some(1798594516));
    let thread: Thread = serde_json::from_value(reply(4)["thread"].clone()).unwrap();
    assert_eq!(thread.id, "01a2a089-d249-7fd1-93ea-3ca30782add4");

    let usage = messages
        .iter()
        .filter(|m| m["method"] == "thread/tokenUsage/updated")
        .map(|m| serde_json::from_value::<TokenUsageNotification>(m["params"].clone()).unwrap())
        .find(|n| n.turn_id == COMPACTION)
        .unwrap();
    let context = context(&usage.token_usage);
    assert_eq!(
        (context.tokens, context.window, context.autocompact_at),
        (18331, Some(258400), None)
    );

    assert_eq!(turn_reason(TurnStatus::Completed), "completed");
    assert_eq!(turn_reason(TurnStatus::Interrupted), "aborted");
    assert_eq!(turn_reason(TurnStatus::Failed), "failed");
}

#[test]
fn subagents_from_their_activity() {
    let activity = |kind: &str| {
        item(json!({
            "type": "subAgentActivity", "id": "c", "kind": kind, "agentThreadId": "child",
            "agentPath": "/root/run_ls", "model": "m", "startedAtMs": 5,
        }))
    };
    let info = agent_info(&activity("started"), Some("p")).unwrap();
    assert_eq!(info.id, "child");
    assert_eq!(info.parent_id.as_deref(), Some("p"));
    assert_eq!(info.agent_type, "default");
    assert_eq!(info.description, "run_ls");
    assert_eq!(info.name.as_deref(), Some("run_ls"));
    assert_eq!(info.model.as_deref(), Some("m"));
    assert_eq!(
        (info.status.as_str(), info.started_ms),
        ("running", Some(5))
    );
    for (kind, status) in [
        ("interacted", "running"),
        ("completed", "completed"),
        ("interrupted", "killed"),
    ] {
        let item = activity(kind);
        assert_eq!(agent_info(&item, None).unwrap().status, status);
        assert!(item_rows(&item, "t", None, Phase::Whole, DOOR).is_empty());
    }
    let message = item(json!({"type": "agentMessage", "id": "m", "text": "x"}));
    assert!(agent_info(&message, None).is_none());
}

#[test]
fn messages_the_fixtures_lack() {
    let user = json!({"type": "userMessage", "id": "u", "content": [
        {"type": "localImage", "path": "/a.png"},
        {"type": "text", "text": "one"},
        {"type": "image", "url": "https://example.invalid/b.png"},
        {"type": "skill", "name": "s", "path": "/s"},
        {"type": "text", "text": "two"},
    ]});
    assert_eq!(
        only_block(user),
        (Role::User, text("one\ntwo\n[Image: /a.png]\n[Image]"))
    );
    assert_eq!(
        only_block(json!({"type": "plan", "id": "p", "text": "1. go"})),
        (Role::Assistant, text("1. go"))
    );
    assert_eq!(
        only_block(json!({"type": "reasoning", "id": "r", "summary": ["a", "b"], "content": []})),
        (
            Role::Assistant,
            Block::Thinking {
                summary: Some("a\n\nb".into())
            }
        )
    );
    assert_eq!(
        only_block(json!({"type": "reasoning", "id": "r", "summary": [], "content": ["raw"]})),
        (Role::Assistant, Block::Thinking { summary: None })
    );
    assert!(whole(json!({"type": "hookPrompt", "id": "h", "fragments": []})).is_empty());
    let other = |kind: &str| Block::Other { kind: kind.into() };
    assert_eq!(
        only_block(json!({"type": "sleep", "id": "s", "durationMs": 1})),
        (Role::Assistant, other("sleep"))
    );
    // A known kind in a shape that doesn't parse.
    let odd = item(json!({"type": "agentMessage", "id": "m", "text": 7}));
    assert!(matches!(odd.kind, ItemKind::Unknown(u) if u.name == "agentMessage"));
    let plan = item(json!({"type": "plan", "id": "p", "text": "x"}));
    assert!(item_rows(&plan, "t", None, Phase::Started, DOOR).is_empty());
}

#[test]
fn commands_that_fail() {
    let command = |status: &str, output: Value, code: Value| {
        let (_, _, text, is_error) = call(json!({
            "type": "commandExecution", "id": "c", "command": "false", "status": status,
            "aggregatedOutput": output, "exitCode": code,
        }));
        (text, is_error)
    };
    assert_eq!(
        command("failed", json!("boom\n"), json!(2)),
        ("Exit code 2\nboom\n".into(), true)
    );
    assert_eq!(
        command("completed", Value::Null, json!(1)),
        ("Exit code 1".into(), true)
    );
    assert_eq!(
        command("failed", Value::Null, Value::Null),
        (String::new(), true)
    );
}

#[test]
fn file_changes() {
    let rows = whole(
        json!({"type": "fileChange", "id": "f", "status": "declined", "changes": [
            {"path": "/a", "kind": {"type": "update", "move_path": "/b"},
             "diff": "@@ -1,2 +1,2 @@\n keep\n--- old\n+new\n@@ -9 +9 @@\n-x\n+y\n"},
            {"path": "/c", "kind": {"type": "delete"}, "diff": "gone\n"},
        ]}),
    );
    assert_eq!(
        rows[0].blocks,
        vec![
            tool_use(
                "f",
                "Edit",
                json!({"file_path": "/a", "old_string": "-- old\nx", "new_string": "new\ny",
                       "move_path": "/b"}),
            ),
            tool_use("f#1", "Delete", json!({"file_path": "/c"})),
        ]
    );
    assert_eq!(
        rows[1].blocks,
        vec![
            result("f", "Declined", true),
            result("f#1", "Declined", true)
        ]
    );
    let failed = call(
        json!({"type": "fileChange", "id": "f", "status": "failed", "changes": [
            {"path": "/c", "kind": {"type": "delete"}, "diff": ""},
        ]}),
    );
    assert_eq!((failed.2.as_str(), failed.3), ("Failed", true));
}

#[test]
fn tool_calls_the_fixtures_lack() {
    let rows = whole(json!({
        "type": "mcpToolCall", "id": "m", "server": "s", "tool": "t", "status": "completed",
        "arguments": {"q": 1},
        "result": {"content": [
            {"type": "text", "text": "a"},
            {"type": "image", "mimeType": "image/png", "data": "aGVsbG8="},
            {"type": "text", "text": "b"},
        ]},
    }));
    assert_eq!(
        rows[0].blocks,
        vec![tool_use("m", "mcp__s__t", json!({"q": 1}))]
    );
    assert_eq!(
        rows[1].blocks,
        vec![Block::ToolResult {
            tool_use_id: "m".into(),
            is_error: false,
            text: "a\nb".into(),
            truncated: false,
            images: vec![ResultImage {
                media_type: "image/png".into(),
                bytes: 5
            }],
        }]
    );
    let failed = call(json!({
        "type": "mcpToolCall", "id": "m", "server": "s", "tool": "t", "status": "failed",
        "arguments": {}, "error": {"message": "no"},
    }));
    assert_eq!((failed.2.as_str(), failed.3), ("no", true));

    let dynamic = |namespace: Value, success: bool| {
        call(json!({
            "type": "dynamicToolCall", "id": "d", "namespace": namespace, "tool": "t",
            "arguments": {"a": 1}, "success": success,
            "contentItems": [{"type": "inputText", "text": "out"}],
        }))
    };
    assert_eq!(
        dynamic(json!("ns"), true),
        ("ns__t".into(), json!({"a": 1}), "out".into(), false)
    );
    assert_eq!(
        dynamic(Value::Null, false),
        ("t".into(), json!({"a": 1}), "out".into(), true)
    );
    assert_eq!(
        call(json!({"type": "webSearch", "id": "w", "query": "q"})),
        (
            "WebSearch".into(),
            json!({"query": "q"}),
            String::new(),
            false
        )
    );
    assert_eq!(
        call(json!({"type": "imageView", "id": "i", "path": "/a.png"})),
        (
            "Read".into(),
            json!({"file_path": "/a.png"}),
            String::new(),
            false
        )
    );
    assert_eq!(
        call(json!({
            "type": "collabAgentToolCall", "id": "c", "tool": "sendMessage", "status": "failed",
            "prompt": "p", "receiverThreadIds": ["x"],
        })),
        (
            "sendMessage".into(),
            json!({"prompt": "p", "agents": ["x"]}),
            String::new(),
            true
        )
    );
}

#[test]
fn shell_wrappers() {
    for (command, script) in [
        ("/bin/bash -lc 'ls -l'", "ls -l"),
        ("/nix/store/x/bin/bash -lc ls", "ls"),
        (
            "/bin/sh -c \"echo \\\"$HOME\\\" \\n\"",
            "echo \"$HOME\" \\n",
        ),
        ("/usr/bin/zsh -lc 'echo '\\''hi'\\'''", "echo 'hi'"),
        ("/usr/bin/fish -c a\\ b", "a b"),
        ("/bin/bash -lc 'say '\"'\"'x'\"'\"", "say 'x'"),
    ] {
        assert_eq!(unwrap_shell(command), script, "{command}");
    }
    for command in [
        "ls -l",
        "bash -lc ls",
        "/bin/python -c 'x'",
        "/bin/bash script.sh",
        "/bin/bash -lc ls -l",
        "/bin/bash -lc 'open",
        "/bin/bash -lc ",
    ] {
        assert_eq!(unwrap_shell(command), command);
    }
}

#[test]
fn long_texts_and_inputs_are_cut() {
    // The surrogate pair would straddle the limit, so it is left out whole.
    let long = format!("{}\u{1f600}", "a".repeat(7999));
    let (_, block) = only_block(json!({"type": "agentMessage", "id": "m", "text": long}));
    assert_eq!(
        block,
        Block::Text {
            text: "a".repeat(7999),
            truncated: true
        }
    );
    let rows = whole(json!({
        "type": "mcpToolCall", "id": "m", "server": "s", "tool": "t", "status": "completed",
        "arguments": {"deep": [{"s": "b".repeat(3000)}]},
        "result": {"content": [{"type": "text", "text": "c".repeat(9000)}]},
    }));
    let Block::ToolUse { input, .. } = &rows[0].blocks[0] else {
        panic!("no tool_use");
    };
    assert_eq!(input["deep"][0]["s"].as_str().unwrap().len(), 2000);
    let Block::ToolResult {
        text, truncated, ..
    } = &rows[1].blocks[0]
    else {
        panic!("no tool_result");
    };
    assert_eq!((text.len(), *truncated), (8000, true));
}
