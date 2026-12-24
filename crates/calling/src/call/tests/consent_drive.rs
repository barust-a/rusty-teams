//! The recording notice in the real drive loop: what the microphone does before and after it.
use super::recovery_drive::{MeetingTab, demo_engine, demo_meeting, demo_options, endpoint};
use super::*;
use serde_json::json;

const OWN_MRI: &str = "8:orgid:local";

enum Step {
    Command(CallCommand),
    /// The second command waits while the call loop answers the first one.
    Together(Vec<CallCommand>),
    Teams(&'static str, serde_json::Value),
    /// Arrives from Teams while it answers the next consent.
    DuringAnswer(Vec<Step>),
    /// Waits until the notice is `asked` for, then checks the microphone.
    Mic {
        asked: bool,
        on: bool,
    },
    /// Waits until the microphone is on.
    MicOn,
    /// Waits until the accepted notice no longer holds the microphone back.
    Settled,
    /// The connection to Teams comes back at a new address.
    Reconnected,
    /// Waits until Teams was asked twice for the roster and sent none.
    NoRosterCame,
}

use Step::{
    Command, DuringAnswer, Mic, MicOn, NoRosterCame, Reconnected, Settled, Teams, Together,
};

fn unmute() -> Step {
    Command(CallCommand::Mute(MuteCommand::Unmute))
}

fn consent(required: bool) -> Step {
    Teams("conversationUpdate", consent_details(required))
}

fn consent_details(required: bool) -> serde_json::Value {
    json!({"meetingDetails": recording_consent(required)})
}

fn recording_consent(required: bool) -> serde_json::Value {
    json!({"recordingConsentDetails": {
        "explicitRecordingConsentEnabled": true, "consentActivelyRequired": required
    }})
}

fn organizer_mutes() -> Step {
    Teams("rosterUpdate", roster_with_organizer_mute())
}

fn roster_with_organizer_mute() -> serde_json::Value {
    json!({"type": "Delta", "sequenceNumber": 9, "participants": {OWN_MRI: {
        "state": "active",
    "endpoints": {"ep": {"call": {"mediaStreams": [{"type": "audio", "serverMuted": true}]}}}
    }}})
}

fn callback(s: &setup::DriveState, name: &str, body: &serde_json::Value) -> TrouterCallback {
    TrouterCallback {
        request_id: 1,
        content_encoding: None,
        path: format!("callAgent/{}/1/conversation/{name}/", s.links.call_id()),
        body: body.to_string(),
    }
}

fn recorded(timeline: &Timeline, detail: &str) -> bool {
    timeline
        .entries()
        .iter()
        .any(|entry| entry.detail == detail)
}

/// Joins a demo meeting, runs the steps and hangs up. Returns the timeline of the consent.
async fn run(join_details: serde_json::Value, steps: Vec<Step>) -> Vec<String> {
    run_call(join_details, steps).await.0
}

/// Like `run`, with each state of the microphone the call reported.
async fn run_call(join_details: serde_json::Value, steps: Vec<Step>) -> (Vec<String>, Vec<bool>) {
    run_tab(Arc::new(MeetingTab::with_details(join_details)), steps).await
}

async fn run_tab(tab: Arc<MeetingTab>, steps: Vec<Step>) -> (Vec<String>, Vec<bool>) {
    let during_consent = tab.during_consent.clone();
    let (engine, _events, _stop) = demo_engine(tab).await;
    let (mut handle, mut control) = crate::control::call_channel();
    let (callbacks, received) = mpsc::unbounded_channel();
    let mut received = Some(received);
    let mut steps = steps.into_iter().peekable();
    let mut finished = false;
    let timeline = Timeline::new(false);
    let before_tick = |s: &mut setup::DriveState, _: &CallState| {
        if let Some(received) = received.take() {
            s.callbacks = received;
        }
        if finished {
            return;
        }
        let on = s.track.enabled();
        assert!(!(on && s.muted), "muted, but the microphone is sent");
        // A check wakes nothing, so go on until a step gives the call something to do.
        while s.callbacks.is_empty() && !finished {
            match steps.peek() {
                Some(Mic { asked, .. }) if s.consent.is_pending() != *asked => return,
                Some(MicOn) if !on => return,
                Some(NoRosterCame) if !recorded(&timeline, "no roster snapshot") => return,
                Some(Settled) if s.consent == ConsentGate::Restoring => return,
                _ => {}
            }
            match steps.next() {
                Some(Mic { on: expected, .. }) => assert_eq!(on, expected),
                Some(MicOn | Settled | NoRosterCame) => {}
                Some(Reconnected) => {
                    engine.inner.announce_endpoint(endpoint("after"));
                }
                Some(Command(command)) => {
                    handle.commands.send(command).unwrap();
                    return;
                }
                Some(Together(commands)) => {
                    finished = commands.contains(&CallCommand::Hangup);
                    for command in commands {
                        handle.commands.send(command).unwrap();
                    }
                    return;
                }
                Some(Teams(name, body)) => {
                    callbacks.send(callback(s, name, &body)).unwrap();
                }
                Some(DuringAnswer(steps)) => {
                    let arrivals: Vec<_> = steps
                        .iter()
                        .map(|step| match step {
                            Teams(name, body) => callback(s, name, body),
                            _ => unreachable!("only Teams sends something here"),
                        })
                        .collect();
                    let callbacks = callbacks.clone();
                    *during_consent.lock().unwrap() = Some(Box::new(move || {
                        for arrival in arrivals {
                            callbacks.send(arrival).unwrap();
                        }
                    }));
                }
                None => {
                    finished = true;
                    handle.commands.send(CallCommand::Hangup).unwrap();
                }
            }
        }
    };
    let mut live = Live::default();
    let options = demo_options();
    let recording = Arc::default();
    let mut state = CallState::Connecting;
    let mut report = CallReport::default();
    // Boxed: the call loop is too large for the stack of a test thread.
    let call = Box::pin(drive(
        &engine.inner,
        &options,
        &timeline,
        &recording,
        demo_meeting(),
        &mut live,
        &mut control,
        &mut state,
        &mut report,
        before_tick,
    ));
    let result = timeout(Duration::from_secs(30), call).await;
    live.peers.iter().for_each(PeerConnection::close);
    assert!(matches!(result, Ok(Ok(()))) && finished, "{result:?}");
    let log = timeline
        .entries()
        .into_iter()
        .filter(|entry| entry.label == "recording consent")
        .map(|entry| entry.detail)
        .collect();
    let mut on = Vec::new();
    while let Ok(update) = handle.updates.try_recv() {
        if let CallUpdate::Muted(muted) = update {
            on.push(!muted);
        }
    }
    (log, on)
}

#[tokio::test]
async fn accepting_the_notice_brings_the_microphone_back() {
    let tab = Arc::new(MeetingTab::with_details(json!(null)));
    let (log, _) = run_tab(
        tab.clone(),
        vec![
            unmute(),
            MicOn,
            consent(true),
            Mic {
                asked: true,
                on: false,
            },
            Command(CallCommand::ConsentToRecording),
            Mic {
                asked: false,
                on: true,
            },
        ],
    )
    .await;
    assert_eq!(
        log,
        [
            "required, microphone muted until accepted",
            "accepted, microphone comes back",
            "microphone unmuted"
        ]
    );
    assert!(tab.heard_unmute().await);
}

#[tokio::test]
async fn the_microphone_chosen_before_joining_a_recorded_meeting_starts_after_accepting() {
    run(
        recording_consent(true),
        vec![
            Mic {
                asked: true,
                on: false,
            },
            unmute(),
            Command(CallCommand::ConsentToRecording),
            Mic {
                asked: false,
                on: true,
            },
        ],
    )
    .await;
}

#[tokio::test]
async fn a_microphone_muted_by_the_user_or_the_organizer_stays_muted() {
    let mute = || Command(CallCommand::Mute(MuteCommand::Mute));
    for muted_by in [mute, organizer_mutes] {
        run(
            json!(null),
            vec![
                unmute(),
                MicOn,
                consent(true),
                Mic {
                    asked: true,
                    on: false,
                },
                muted_by(),
                Command(CallCommand::ConsentToRecording),
                Mic {
                    asked: false,
                    on: false,
                },
            ],
        )
        .await;
    }
}

#[tokio::test]
async fn a_recording_without_required_consent_leaves_the_microphone_on() {
    let log = run(
        json!(null),
        vec![
            unmute(),
            MicOn,
            consent(false),
            Mic {
                asked: false,
                on: true,
            },
        ],
    )
    .await;
    assert!(log.is_empty());
}

#[tokio::test]
async fn the_microphone_does_not_open_by_itself_when_teams_stops_asking() {
    let log = run(
        json!(null),
        vec![
            unmute(),
            MicOn,
            consent(true),
            Mic {
                asked: true,
                on: false,
            },
            consent(false),
            Mic {
                asked: false,
                on: false,
            },
            unmute(),
            MicOn,
        ],
    )
    .await;
    assert_eq!(log[1..], ["no longer required, microphone stays muted"]);
}

#[tokio::test]
async fn teams_confirming_the_accepted_notice_leaves_the_microphone_on() {
    run(
        json!(null),
        vec![
            unmute(),
            MicOn,
            consent(true),
            Command(CallCommand::ConsentToRecording),
            Mic {
                asked: false,
                on: true,
            },
            consent(false),
            Mic {
                asked: false,
                on: true,
            },
        ],
    )
    .await;
}

#[tokio::test]
async fn a_microphone_that_stayed_on_after_a_reconnect_comes_back_too() {
    let mut tab = MeetingTab::with_details(json!(null));
    tab.missed_roster = Some(json!(null));
    run_tab(
        Arc::new(tab),
        vec![
            unmute(),
            MicOn,
            Reconnected,
            NoRosterCame,
            consent(true),
            Mic {
                asked: true,
                on: false,
            },
            Command(CallCommand::ConsentToRecording),
            MicOn,
        ],
    )
    .await;
}

#[tokio::test]
async fn an_organizer_mute_wins_over_the_microphone_chosen_before_joining() {
    let (log, _) = run_call(
        recording_consent(true),
        vec![
            Mic {
                asked: true,
                on: false,
            },
            organizer_mutes(),
            unmute(),
            Command(CallCommand::ConsentToRecording),
            Mic {
                asked: false,
                on: false,
            },
            unmute(),
            MicOn,
        ],
    )
    .await;
    assert_eq!(
        log[1..],
        [
            "accepted, microphone comes back",
            "microphone stays muted after all"
        ]
    );
}

#[tokio::test]
async fn a_call_without_audio_stays_silent_after_accepting() {
    let log = run(
        json!(null),
        vec![
            consent(true),
            Mic {
                asked: true,
                on: false,
            },
            Command(CallCommand::DisableAudio),
            unmute(),
            Command(CallCommand::ConsentToRecording),
            Mic {
                asked: false,
                on: false,
            },
        ],
    )
    .await;
    assert_eq!(
        log[1..],
        [
            "accepted, microphone comes back",
            "microphone stays muted after all"
        ]
    );
}

#[tokio::test]
async fn a_double_click_accepts_the_notice_once() {
    let log = run(
        json!(null),
        vec![
            unmute(),
            MicOn,
            consent(true),
            Mic {
                asked: true,
                on: false,
            },
            Together(vec![
                CallCommand::ConsentToRecording,
                CallCommand::ConsentToRecording,
            ]),
            MicOn,
        ],
    )
    .await;
    assert_eq!(
        log[1..],
        ["accepted, microphone comes back", "microphone unmuted"]
    );
}

#[tokio::test]
async fn an_organizer_mute_during_the_answer_to_teams_wins() {
    let log = run(
        json!(null),
        vec![
            unmute(),
            MicOn,
            consent(true),
            Mic {
                asked: true,
                on: false,
            },
            DuringAnswer(vec![organizer_mutes()]),
            Command(CallCommand::ConsentToRecording),
            Mic {
                asked: false,
                on: false,
            },
        ],
    )
    .await;
    assert_eq!(log[1..], ["accepted, microphone comes back"]);
}

#[tokio::test]
async fn what_silences_the_call_during_the_answer_to_teams_keeps_the_microphone_off() {
    for silencing in [
        CallCommand::Mute(MuteCommand::Mute),
        CallCommand::DisableAudio,
        CallCommand::Hold(true),
        CallCommand::HoldForSwitch,
        CallCommand::Hangup,
    ] {
        let tab = Arc::new(MeetingTab::with_details(json!(null)));
        let (_, on) = run_tab(
            tab.clone(),
            vec![
                consent(true),
                Mic {
                    asked: true,
                    on: false,
                },
                Together(vec![
                    CallCommand::Mute(MuteCommand::Unmute),
                    CallCommand::ConsentToRecording,
                    silencing.clone(),
                ]),
                Mic {
                    asked: false,
                    on: false,
                },
                Settled,
                Mic {
                    asked: false,
                    on: false,
                },
            ],
        )
        .await;
        assert!(!on.contains(&true), "{silencing:?}: {on:?}");
        assert!(
            !tab.heard_unmute().await,
            "{silencing:?}: Teams got an unmute"
        );
    }
}

/// The organizer may have muted the user meanwhile, also when Teams sends no roster.
#[tokio::test]
async fn after_a_reconnect_during_the_notice_only_the_user_turns_the_microphone_on() {
    for missed_roster in [json!(null), roster_with_organizer_mute()] {
        let mut tab = MeetingTab::with_details(json!(null));
        tab.missed_roster = Some(missed_roster);
        let (log, _) = run_tab(
            Arc::new(tab),
            vec![
                unmute(),
                MicOn,
                consent(true),
                Mic {
                    asked: true,
                    on: false,
                },
                Reconnected,
                Command(CallCommand::ConsentToRecording),
                Settled,
                Mic {
                    asked: false,
                    on: false,
                },
                unmute(),
                MicOn,
            ],
        )
        .await;
        assert_eq!(log[1..], ["accepted, microphone stays muted"]);
    }
}
