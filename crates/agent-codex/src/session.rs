//! One thread of an [`AppServer`](crate::server::AppServer), and what comes out of it.

use std::path::PathBuf;

use claude_hub::protocol::{Answers, ContextInfo, ModEvent, Question};
use serde_json::{Map, Value, json};

use crate::rpc::RpcError;
use crate::server::{AppServer, Error};
use crate::wire::{FileUpdateChange, RateLimits, TurnReply};

pub type Limits = RateLimits;

const INVALID_REQUEST: i64 = -32600;

#[derive(Debug, Clone)]
pub enum Event {
    /// Rows, agents, turns and agent reports.
    Hub(ModEvent),
    Context {
        agent_id: Option<String>,
        context: ContextInfo,
    },
    Settings {
        model: String,
        effort: Option<String>,
    },
    Name(Option<String>),
    Approval(Approval),
    Question {
        id: String,
        agent_id: Option<String>,
        questions: Vec<Question>,
    },
    /// An approval or question was settled without an answer from here.
    RequestClosed {
        id: String,
    },
    Limits(Limits),
    /// The server went away.
    Closed {
        reason: String,
    },
}

#[derive(Debug, Clone)]
pub struct Approval {
    pub id: String,
    pub agent_id: Option<String>,
    pub item_id: String,
    pub reason: Option<String>,
    pub what: What,
    pub decisions: Vec<Decision>,
}

#[derive(Debug, Clone)]
pub enum What {
    Command { command: String, cwd: String },
    FileChange { changes: Vec<FileUpdateChange> },
    Permissions { permissions: Value },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Accept,
    AcceptForSession,
    Decline,
    /// Declines and stops the turn.
    Cancel,
}

#[derive(Debug, Clone)]
pub enum Answer {
    Decision(Decision),
    Answers(Answers),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompted {
    pub turn_id: String,
    /// The prompt went into the turn that was running.
    pub steered: bool,
}

/// A request of the server's that waits for an answer.
#[derive(Debug)]
pub(crate) struct Waiting {
    /// The request's id, as the response repeats it.
    pub(crate) request: Value,
    pub(crate) asks: Asks,
}

#[derive(Debug)]
pub(crate) enum Asks {
    Command(Vec<Decision>),
    FileChange(Vec<Decision>),
    Permissions {
        asked: Value,
        /// The turn that asked, which may be a subagent's.
        thread_id: String,
        turn_id: String,
    },
    /// Each question's id and text.
    Questions(Vec<(String, String)>),
}

impl Waiting {
    /// The response's result, and the thread and turn to interrupt after it.
    fn response(&self, answer: &Answer) -> Result<(Value, Option<(String, String)>), Error> {
        match (&self.asks, answer) {
            (Asks::Command(offered) | Asks::FileChange(offered), Answer::Decision(decision)) => {
                if !offered.contains(decision) {
                    return Err(Error::WrongAnswer);
                }
                let decision = match decision {
                    Decision::Accept => "accept",
                    Decision::AcceptForSession => "acceptForSession",
                    Decision::Decline => "decline",
                    Decision::Cancel => "cancel",
                };
                Ok((json!({ "decision": decision }), None))
            }
            (
                Asks::Permissions {
                    asked,
                    thread_id,
                    turn_id,
                },
                Answer::Decision(decision),
            ) => {
                let granted: Map<String, Value> = match decision {
                    Decision::Accept | Decision::AcceptForSession => asked
                        .as_object()
                        .into_iter()
                        .flatten()
                        .filter(|(_, v)| !v.is_null())
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect(),
                    Decision::Decline | Decision::Cancel => Map::new(),
                };
                let scope = match decision {
                    Decision::AcceptForSession => "session",
                    _ => "turn",
                };
                let result = json!({ "permissions": granted, "scope": scope });
                let interrupt =
                    (*decision == Decision::Cancel).then(|| (thread_id.clone(), turn_id.clone()));
                Ok((result, interrupt))
            }
            (Asks::Questions(questions), Answer::Answers(answers)) => {
                let answers: Map<String, Value> = questions
                    .iter()
                    .filter_map(|(id, question)| {
                        let answer = answers.get(question)?;
                        Some((id.clone(), json!({ "answers": [answer] })))
                    })
                    .collect();
                Ok((json!({ "answers": answers }), None))
            }
            _ => Err(Error::WrongAnswer),
        }
    }
}

#[derive(Clone)]
pub struct Session {
    server: AppServer,
    thread_id: String,
}

impl Session {
    pub(crate) fn new(server: AppServer, thread_id: String) -> Self {
        Self { server, thread_id }
    }

    pub fn thread_id(&self) -> &str {
        &self.thread_id
    }

    /// Starts a turn, or steers the running one.
    pub async fn prompt(&self, text: &str, images: &[PathBuf]) -> Result<Prompted, Error> {
        let mut input = Vec::new();
        if !text.is_empty() || images.is_empty() {
            input.push(json!({ "type": "text", "text": text, "text_elements": [] }));
        }
        input.extend(
            images
                .iter()
                .map(|path| json!({ "type": "localImage", "path": path })),
        );
        let state = self.server.state();
        let thread_id = self.thread_id.clone();
        let params = json!({ "threadId": self.thread_id, "input": input });
        self.server
            .rpc()
            .call_then("turn/start", params, move |reply| {
                let turn_id = serde_json::from_value::<TurnReply>(reply)?.turn.id;
                let steered = state.lock().prompted(&thread_id, &turn_id);
                Ok::<_, serde_json::Error>(Prompted { turn_id, steered })
            })
            .await?
            .map_err(Error::Shape)
    }

    /// Stops the running turn; `false` when none ran.
    pub async fn interrupt(&self) -> Result<bool, Error> {
        let Some(turn_id) = self.server.state().lock().active_turn(&self.thread_id) else {
            return Ok(false);
        };
        self.interrupt_turn(&self.thread_id, &turn_id).await
    }

    async fn interrupt_turn(&self, thread_id: &str, turn_id: &str) -> Result<bool, Error> {
        let params = json!({ "threadId": thread_id, "turnId": turn_id });
        match self.server.rpc().call("turn/interrupt", params).await {
            Ok(_) => Ok(true),
            // The turn ended first.
            Err(RpcError::Server {
                code: INVALID_REQUEST,
                message,
            }) if message.contains("no active turn") => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    pub async fn set_model(&self, model: &str) -> Result<(), Error> {
        let models = self.server.models().await?;
        if !models.iter().any(|m| m.model == model) {
            return Err(Error::UnknownModel {
                name: model.to_string(),
                known: models.into_iter().map(|m| m.model).collect(),
            });
        }
        self.update_settings(json!({ "threadId": self.thread_id, "model": model }))
            .await
    }

    pub async fn set_effort(&self, effort: &str) -> Result<(), Error> {
        let models = self.server.models().await?;
        let current = self.server.state().lock().model(&self.thread_id);
        let mine = models.iter().filter(|m| Some(&m.model) == current.as_ref());
        // A model the list leaves out is checked against every listed one's efforts.
        let among: Vec<_> = if mine.clone().next().is_some() {
            mine.collect()
        } else {
            models.iter().collect()
        };
        let mut known = Vec::new();
        for option in among.iter().flat_map(|m| &m.supported_reasoning_efforts) {
            if !known.contains(&option.reasoning_effort) {
                known.push(option.reasoning_effort.clone());
            }
        }
        if !known.iter().any(|k| k == effort) {
            return Err(Error::UnknownEffort {
                name: effort.to_string(),
                known,
            });
        }
        self.update_settings(json!({ "threadId": self.thread_id, "effort": effort }))
            .await
    }

    async fn update_settings(&self, params: Value) -> Result<(), Error> {
        self.server
            .rpc()
            .call("thread/settings/update", params)
            .await?;
        Ok(())
    }

    pub async fn compact(&self) -> Result<(), Error> {
        let params = json!({ "threadId": self.thread_id });
        self.server
            .rpc()
            .call("thread/compact/start", params)
            .await?;
        Ok(())
    }

    pub async fn rename(&self, name: &str) -> Result<(), Error> {
        let params = json!({ "threadId": self.thread_id, "name": name });
        self.server.rpc().call("thread/name/set", params).await?;
        Ok(())
    }

    pub async fn answer(&self, request_id: &str, answer: Answer) -> Result<(), Error> {
        let (request, result, interrupt) = {
            let state = self.server.state();
            let mut state = state.lock();
            let waiting = state
                .waiting(&self.thread_id)
                .ok_or(Error::UnknownRequest)?;
            let (result, interrupt) = waiting
                .get(request_id)
                .ok_or(Error::UnknownRequest)?
                .response(&answer)?;
            let request = waiting
                .remove(request_id)
                .ok_or(Error::UnknownRequest)?
                .request;
            (request, result, interrupt)
        };
        self.server.rpc().respond(&request, Ok(result))?;
        if let Some((thread_id, turn_id)) = interrupt {
            self.interrupt_turn(&thread_id, &turn_id).await?;
        }
        Ok(())
    }

    /// Unsubscribes from the thread; its events end.
    pub async fn close(&self) -> Result<(), Error> {
        let state = self.server.state();
        let thread_id = self.thread_id.clone();
        let params = json!({ "threadId": self.thread_id });
        self.server
            .rpc()
            .call_then("thread/unsubscribe", params, move |_| {
                state.lock().remove(&thread_id);
            })
            .await?;
        Ok(())
    }
}
