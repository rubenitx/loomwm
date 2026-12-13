use std::{collections::HashMap, io, thread};

use gpui::{AnyElement, ClickEvent, ClipboardItem, Context, div, prelude::*, px};
use loom_assist::{
    CODEX_PENDING, Cli, Event, Provider, Status, prompt,
    windows::{Approval, WindowsCli},
};
use serde_json::{Value, json};

use super::{ButtonKind, Field, SettingsView, TextInput, button, field, kit, muted};

const SUGGESTIONS: &[&str] = &[
    "Caps Lock as Ctrl",
    "Side buttons = back/forward",
    "Change accent colour",
    "Logitech: thumb button = Ctrl+C",
];

#[derive(Default)]
pub(super) struct Assistant {
    pub input: TextInput,
    provider: Provider,
    statuses: [Option<Status>; 3],
    messages: Vec<(bool, String)>,
    cards: Vec<Card>,
    error: Option<String>,
    busy: bool,
    change_pending: bool,
    login_pending: bool,
    detect_pending: bool,
    guide: bool,
}

struct Card {
    proposal: Proposal,
    state: CardState,
}

struct Proposal {
    tool: String,
    args: Value,
    diff: String,
    notice: Option<String>,
    approval: Option<Approval>,
}

enum CardState {
    Proposed,
    Applied(String),
    Discarded,
    Undone,
    Failed(String),
}

enum Update {
    Text(String),
    Proposal(Box<Proposal>),
    Error(String),
    Done,
}

fn propose(name: String, mut args: Value) -> io::Result<Option<Proposal>> {
    if !(matches!(name.as_str(), "plan_logitech_change")
        || name.starts_with("set_")
        || name.starts_with("remove_"))
        || !loom_assist::TOOLS.contains(&name.as_str())
    {
        return Ok(None);
    }
    let mut approval = Approval::open()?;
    let logitech = name == "plan_logitech_change";
    if !logitech {
        args["dry_run"] = json!(true);
    }
    let preview = approval.call(&name, args.clone())?;
    let Some(token) = preview["plan_token"].as_str() else {
        return Ok(None);
    };
    let Some(diff) = preview["diff"].as_str() else {
        return Ok(None);
    };
    let (tool, args) = if logitech {
        ("apply_logitech_change".into(), json!({"plan_token":token}))
    } else {
        args["plan_token"] = json!(token);
        (name, args)
    };
    Ok(Some(Proposal {
        tool,
        args,
        diff: diff.into(),
        notice: preview["notice"].as_str().map(str::to_owned),
        approval: Some(approval),
    }))
}

impl SettingsView {
    pub(super) fn detect_assistant(&mut self, cx: &mut Context<Self>) {
        if self.assistant.detect_pending {
            return;
        }
        self.assistant.detect_pending = true;
        let task = cx
            .background_executor()
            .spawn(async { Provider::ALL.map(|provider| Some(WindowsCli.status(provider))) });
        cx.spawn(async move |entity, cx| {
            let statuses = task.await;
            let _ = entity.update(cx, |this, cx| {
                this.assistant.statuses = statuses;
                this.assistant.detect_pending = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn sign_in_assistant(&mut self, cx: &mut Context<Self>) {
        if self.assistant.login_pending {
            return;
        }
        self.assistant.login_pending = true;
        self.assistant.error = None;
        let provider = self.assistant.provider;
        let task = cx
            .background_executor()
            .spawn(async move { WindowsCli.sign_in(provider) });
        cx.spawn(async move |entity, cx| {
            let result = task.await;
            let _ = entity.update(cx, |this, cx| {
                this.assistant.login_pending = false;
                this.assistant.error = result.err().map(|error| error.to_string());
                this.detect_assistant(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn send_assistant(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.assistant;
        if !state.can_chat() || state.input.text.trim().is_empty() {
            return;
        }
        let request: String = std::mem::take(&mut state.input)
            .text
            .trim()
            .chars()
            .take(4000)
            .collect();
        let history = state.messages.clone();
        let provider = state.provider;
        state.messages.push((true, request.clone()));
        state.messages.push((false, String::new()));
        if state.messages.len() > 24 {
            state.messages.drain(..2);
        }
        state.busy = true;
        state.error = None;
        let (send, receive) = async_channel::bounded(32);
        thread::spawn(move || {
            let (config, devices) = Approval::open()
                .map(|mut approval| approval.context())
                .unwrap_or_default();
            let prompt = prompt(provider, &config, &devices, &history, &request);
            let mut candidates = HashMap::new();
            let outcome = WindowsCli.chat(provider, &prompt, &mut |event| {
                let update = match event {
                    Event::Text(text) => Update::Text(text),
                    Event::ToolCall {
                        id,
                        name,
                        arguments,
                    } => {
                        if candidates.len() < 32 {
                            candidates.insert(id, (name, arguments));
                        }
                        return;
                    }
                    Event::ToolResult { id, failed, .. } => {
                        let Some((name, args)) = candidates.remove(&id) else {
                            return;
                        };
                        if failed {
                            return;
                        }
                        match propose(name, args) {
                            Ok(Some(proposal)) => Update::Proposal(Box::new(proposal)),
                            Ok(None) => return,
                            Err(error) => Update::Error(error.to_string()),
                        }
                    }
                    Event::Error(error) => Update::Error(error),
                    Event::Done => return,
                };
                let _ = send.send_blocking(update);
            });
            if let Err(error) = outcome {
                let _ = send.send_blocking(Update::Error(error.to_string()));
            }
            let _ = send.send_blocking(Update::Done);
        });
        cx.spawn(async move |entity, cx| {
            while let Ok(update) = receive.recv().await {
                if entity
                    .update(cx, |this, cx| {
                        let state = &mut this.assistant;
                        match update {
                            Update::Text(text) => {
                                if let Some((_, bubble)) = state.messages.last_mut() {
                                    bubble.extend(
                                        text.chars().take(32_000usize.saturating_sub(bubble.len())),
                                    );
                                }
                            }
                            Update::Proposal(proposal) => {
                                if state.cards.len() >= 16 {
                                    state.cards.remove(0);
                                }
                                state.cards.push(Card {
                                    proposal: *proposal,
                                    state: CardState::Proposed,
                                });
                            }
                            Update::Error(error) => state.error = Some(error),
                            Update::Done => {
                                state.busy = false;
                                if state.error.is_none()
                                    && let Some(Status::Installed { signed_in, .. }) =
                                        &mut state.statuses[provider as usize]
                                {
                                    *signed_in = Some(true);
                                }
                            }
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn execute_assistant(&mut self, index: usize, undo: bool, cx: &mut Context<Self>) {
        let state = &mut self.assistant;
        if state.busy || state.change_pending {
            return;
        }
        let Some(card) = state.cards.get_mut(index) else {
            return;
        };
        let logitech = card.proposal.tool == "apply_logitech_change";
        let (tool, mut args) = match (&card.state, undo) {
            (CardState::Proposed, false) => {
                (card.proposal.tool.clone(), card.proposal.args.clone())
            }
            (CardState::Applied(token), true) => (
                (if logitech {
                    "undo_logitech_change"
                } else {
                    "undo_last_change"
                })
                .into(),
                json!({"undo_token":token,"dry_run":true}),
            ),
            _ => return,
        };
        let Some(mut approval) = card.proposal.approval.take() else {
            return;
        };
        state.change_pending = true;
        let task = cx.background_executor().spawn(async move {
            let outcome = (|| {
                if undo && !logitech {
                    let preview = approval.call(&tool, args.clone())?;
                    args["plan_token"] = preview["plan_token"].clone();
                }
                args["dry_run"] = json!(false);
                approval.call(&tool, args)
            })();
            (approval, outcome)
        });
        cx.spawn(async move |entity, cx| {
            let (approval, result) = task.await;
            let _ = entity.update(cx, |this, cx| {
                let state = &mut this.assistant;
                state.change_pending = false;
                let card = &mut state.cards[index];
                card.proposal.approval = Some(approval);
                card.state = match result {
                    Ok(result) if result["applied"] == true => {
                        card.proposal.notice = result["notice"]
                            .as_str()
                            .or(result["reload_error"].as_str())
                            .map(str::to_owned);
                        if undo {
                            CardState::Undone
                        } else {
                            CardState::Applied(
                                result["undo_token"].as_str().unwrap_or_default().into(),
                            )
                        }
                    }
                    Ok(_) => CardState::Failed("No change was written.".into()),
                    Err(error) => CardState::Failed(error.to_string()),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn assistant_page(&self, cx: &Context<Self>) -> AnyElement {
        let state = &self.assistant;
        let provider = state.provider;
        let accent = self.accent();
        let can_chat = state.can_chat();
        let status = &state.statuses[provider as usize];
        let providers = Provider::ALL.into_iter().map(|choice| {
            button(
                ("assistant-provider", choice as usize),
                choice.label(),
                if choice == provider {
                    ButtonKind::Primary
                } else {
                    ButtonKind::Outline
                },
                accent,
                !state.busy && !state.change_pending && !state.login_pending,
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if !this.assistant.busy
                    && !this.assistant.change_pending
                    && !this.assistant.login_pending
                    && this.assistant.provider != choice
                {
                    this.assistant.provider = choice;
                    this.assistant.messages.clear();
                    this.assistant.error = None;
                    this.assistant.guide = false;
                    cx.notify();
                }
            }))
        });
        let (chip, version) = match status {
            None => ("Checking…", ""),
            Some(Status::Missing) => ("Missing", ""),
            Some(Status::Installed {
                version,
                signed_in: Some(true),
            }) => ("Signed in", version.as_str()),
            Some(Status::Installed { version, .. }) => ("Installed", version.as_str()),
        };
        let mut row = div()
            .flex()
            .flex_wrap()
            .gap(px(8.0))
            .items_center()
            .child(
                div()
                    .rounded_md()
                    .bg(kit::white(0.08))
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(chip),
            )
            .child(muted(version.to_owned()));
        match status {
            Some(Status::Missing) => {
                row = row.child(
                    button(
                        "assistant-install",
                        "Install",
                        ButtonKind::Outline,
                        accent,
                        true,
                    )
                    .on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| {
                            this.assistant.guide = true;
                            cx.write_to_clipboard(ClipboardItem::new_string(
                                provider.install().into(),
                            ));
                            cx.notify();
                        },
                    )),
                );
            }
            Some(Status::Installed { .. }) => {
                row = row.child(
                    button(
                        "assistant-login",
                        if state.login_pending {
                            "Sign-in console open…"
                        } else {
                            "Sign in"
                        },
                        ButtonKind::Outline,
                        accent,
                        !state.login_pending && !state.busy,
                    )
                    .on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| this.sign_in_assistant(cx)),
                    ),
                );
            }
            None => {}
        }
        row = row.child(
            button(
                "assistant-refresh",
                "Refresh",
                ButtonKind::Ghost,
                accent,
                !state.detect_pending,
            )
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.detect_assistant(cx))),
        );
        let suggestions = SUGGESTIONS.iter().enumerate().map(|(index, suggestion)| {
            button(
                ("assistant-suggestion", index),
                *suggestion,
                ButtonKind::Outline,
                accent,
                can_chat,
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                if this.assistant.can_chat() {
                    this.assistant.input = TextInput::new(*suggestion);
                    this.set_field(Some(Field::Assistant));
                    cx.notify();
                }
            }))
        });
        let bubbles = state.messages.iter().map(|(user, text)| {
            let content = if text.is_empty() && state.busy {
                "Thinking…"
            } else {
                text
            };
            div().flex().when(*user, |el| el.justify_end()).child(
                div()
                    .max_w(px(620.0))
                    .rounded_lg()
                    .bg(kit::white(if *user { 0.13 } else { 0.06 }))
                    .p(px(12.0))
                    .child(kit::eyebrow(
                        if *user { "You" } else { "Assistant" },
                        accent,
                    ))
                    .child(content.to_owned()),
            )
        });
        let cards = state.cards.iter().enumerate().map(|(index, card)| {
            let enabled = !state.busy && !state.change_pending;
            let mut body = div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .rounded_lg()
                .border_1()
                .border_color(kit::white(0.13))
                .p(px(12.0))
                .child(kit::eyebrow("Change preview", accent))
                .child(div().text_size(px(12.0)).child(card.proposal.diff.clone()));
            if let Some(notice) = &card.proposal.notice {
                body = body.child(muted(notice.clone()));
            }
            match &card.state {
                CardState::Proposed => body.child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(
                            button(
                                ("assistant-apply", index),
                                "Apply",
                                ButtonKind::Primary,
                                accent,
                                enabled,
                            )
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, _, cx| {
                                    this.execute_assistant(index, false, cx)
                                },
                            )),
                        )
                        .child(
                            button(
                                ("assistant-discard", index),
                                "Discard",
                                ButtonKind::Outline,
                                accent,
                                enabled,
                            )
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, _, cx| {
                                    if !this.assistant.busy && !this.assistant.change_pending {
                                        this.assistant.cards[index].state = CardState::Discarded;
                                        this.assistant.cards[index].proposal.approval = None;
                                        cx.notify();
                                    }
                                },
                            )),
                        ),
                ),
                CardState::Applied(_) => body.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(muted("Applied"))
                        .child(
                            button(
                                ("assistant-undo", index),
                                "Undo",
                                ButtonKind::Outline,
                                accent,
                                enabled,
                            )
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, _, cx| {
                                    this.execute_assistant(index, true, cx)
                                },
                            )),
                        ),
                ),
                CardState::Discarded => body.child(muted("Discarded")),
                CardState::Undone => body.child(muted("Undone")),
                CardState::Failed(error) => body.child(muted(error.clone())),
            }
        });
        div().flex().flex_col().gap(px(12.0))
            .child(div().flex().flex_wrap().gap(px(8.0)).children(providers))
            .child(row)
            .when(state.guide, |el| el.child(muted(format!("Copied. Run this in a terminal, then click Refresh: {}", provider.install()))))
            .when(provider == Provider::Codex, |el| el.child(muted(CODEX_PENDING)))
            .when(provider == Provider::Gemini && state.login_pending, |el| el.child(muted("Choose Sign in with Google (use /auth if prompted), then exit the Gemini console.")))
            .child(muted("Your provider receives the conversation and relevant settings, device or window information. loomwm does not store your sign-in credentials."))
            .child(div().flex().flex_wrap().gap(px(6.0)).children(suggestions))
            .when(!state.messages.is_empty() || !state.cards.is_empty(), |el| {
                el.child(div().id("assistant-transcript").flex().flex_col().gap(px(8.0))
                    .max_h(px(300.0)).overflow_y_scroll().pr(px(6.0)).children(bubbles).children(cards))
            })
            .when_some(state.error.as_ref(), |el, error| el.child(muted(error.clone())))
            .when(can_chat || state.busy, |el| el.child(div().flex().gap(px(8.0)).items_center()
                .child(field("assistant-input", &state.input, "Ask about a setting…", self.field == Some(Field::Assistant), false, accent).flex_1()
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| { this.set_field(Some(Field::Assistant)); cx.notify(); })))
                .child(button("assistant-send", "Send", ButtonKind::Primary, accent, can_chat && !state.input.text.trim().is_empty())
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.send_assistant(cx))))))
            .into_any_element()
    }
}

impl Assistant {
    fn can_chat(&self) -> bool {
        !self.busy
            && !self.change_pending
            && !self.login_pending
            && self.provider != Provider::Codex
            && matches!(
                self.statuses[self.provider as usize],
                Some(Status::Installed {
                    signed_in: None | Some(true),
                    ..
                })
            )
    }
}
