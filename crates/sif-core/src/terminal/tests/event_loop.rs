use super::*;
use crate::actions::{Keymap, parse_single_action_list};
use crate::options::Options;
use sif_tui::key;

fn terminal(keymap: Keymap) -> Terminal {
    super::super::test_terminal(Options {
        keymap,
        ..Options::default()
    })
}

fn take_inbox(terminal: &Terminal) -> mpsc::Receiver<LoopEvent> {
    terminal
        .0
        .channels
        .receivers
        .lock()
        .unwrap()
        .take()
        .unwrap()
        .inbox
}

fn actions(text: &str) -> Vec<Action> {
    parse_single_action_list(text, false).unwrap()
}

fn input(loop_: &EventLoop<'_>) -> String {
    loop_.locked.input.text.iter().collect()
}

#[test]
fn shutdown_before_startup() {
    let terminal = terminal(Keymap::new());
    terminal.request_quit();
    terminal.run_loop().unwrap();
    assert!(terminal.has_exited());
    terminal.0.event_box.wait(|events| {
        assert!(matches!(
            events.remove(&crate::events::EventType::Quit),
            Some(CoreEvent::Quit(QuitSignal {
                code: EXIT_INTERRUPT,
                err: None
            }))
        ));
    });
    assert!(terminal.start(None).is_err());
}

#[test]
fn queued_startup_can_still_be_canceled() {
    let terminal = terminal(Keymap::new());
    terminal.start(None).unwrap();
    terminal.request_quit();
    terminal.run_loop().unwrap();
    assert!(terminal.has_exited());
    assert!(terminal.0.input.lock().unwrap().is_some());
}

#[test]
fn internal_events_coalesce_without_consuming_keys_or_callbacks() {
    let terminal = terminal(Keymap::from([
        (EventType::Result.into(), actions("put(a)")),
        (EventType::Load.into(), actions("put(b)")),
    ]));
    let channels = &terminal.0.channels;
    let (permit, _) = mpsc::sync_channel(1);
    let mut loop_ = EventLoop::new(&terminal.0, take_inbox(&terminal), permit);
    channels.send(LoopEvent::Internal(EventType::Result.as_event()));
    channels.send(LoopEvent::Key(key('x')));
    channels.send(LoopEvent::Callback(VersionedCallback {
        version: 0,
        callback: Box::new(|loop_| {
            loop_.locked.input.text.push('c');
            loop_.locked.input.cx += 1;
        }),
    }));
    channels.send(LoopEvent::Internal(EventType::Load.as_event()));
    channels.send(LoopEvent::Callback(VersionedCallback {
        version: 1,
        callback: Box::new(|_| panic!("stale callback ran")),
    }));
    for expected in ["ab", "abx", "abxc"] {
        let event = loop_.receive_batch().unwrap();
        loop_.locked.relock();
        assert!(loop_.prepare_batch(event));
        assert!(loop_.process_iteration());
        assert_eq!(input(&loop_), expected);
        loop_.locked.unlock();
    }
    assert!(loop_.deferred.is_empty());
    assert!(loop_.inbox.try_recv().is_err());
}

#[test]
fn bracketed_paste_fires_change_once() {
    let terminal = terminal(Keymap::from([
        (
            EventType::BracketedPasteBegin.into(),
            vec![Action::new(ActionType::BracketedPasteBegin)],
        ),
        (
            EventType::BracketedPasteEnd.into(),
            vec![Action::new(ActionType::BracketedPasteEnd)],
        ),
        (EventType::Change.into(), actions("put(!)")),
    ]));
    let (permit, _) = mpsc::sync_channel(1);
    let mut loop_ = EventLoop::new(&terminal.0, take_inbox(&terminal), permit);
    loop_.locked.relock();
    loop_.locked.wait.searching = false;
    for (event, expected, changed, pending) in [
        (EventType::BracketedPasteBegin.as_event(), "", false, false),
        (key('é'), "é", false, true),
        (key('ß'), "éß", false, true),
        (EventType::BracketedPasteEnd.as_event(), "éß!", true, true),
    ] {
        loop_.changed = false;
        loop_.query_changed = false;
        assert!(loop_.prepare_batch(LoopEvent::Key(event)));
        assert!(loop_.process_iteration());
        assert_eq!(input(&loop_), expected);
        assert_eq!(loop_.changed, changed);
        // An explicit wait in the same key binding can see its own edit,
        // even though ordinary search dispatch is deferred until paste-end.
        assert_eq!(loop_.search_pending(), pending);
    }
}

#[test]
fn binding_slots_survive_trigger_unbind_and_rebind() {
    let a = key('a').into();
    let b = key('b').into();
    let terminal = terminal(Keymap::from([
        (a, actions("change-nth(1|2|3)")),
        (b, actions("change-nth(1|2|3)")),
    ]));
    let (permit, _) = mpsc::sync_channel(1);
    let mut loop_ = EventLoop::new(&terminal.0, take_inbox(&terminal), permit);
    loop_.locked.relock();
    let bindings = |text: &str| {
        actions(text)
            .into_iter()
            .map(Invocation::from)
            .collect::<Vec<_>>()
    };
    let slot = ActionSlot { event: a, index: 0 };
    assert!(loop_.do_actions(&bindings("trigger(a)+unbind(a)")));
    assert_eq!(loop_.locked.binding.argument_overrides[&slot], "2|3|1");
    assert!(!loop_.locked.binding.keymap.contains_key(&a));
    assert!(loop_.do_actions(&bindings("trigger(b)+rebind(a)")));
    assert_eq!(
        loop_.locked.binding.argument_overrides[&ActionSlot { event: b, index: 0 }],
        "3|1|2"
    );
    assert_eq!(loop_.locked.binding.argument_overrides[&slot], "2|3|1");
    assert_eq!(loop_.actions_for(a)[0].slot, Some(slot));
}

#[test]
fn callback_wait_appends_pending_actions_with_binding_identity() {
    let key = key('w').into();
    let terminal = terminal(Keymap::from([(key, actions("wait+put(x)"))]));
    let (permit, _) = mpsc::sync_channel(1);
    let mut loop_ = EventLoop::new(&terminal.0, take_inbox(&terminal), permit);
    loop_.locked.relock();
    loop_.locked.wait.blocked = true;
    let actions = loop_.actions_for(key);
    assert!(loop_.do_actions(&actions));
    assert!(loop_.locked.wait.pending.is_empty());
    loop_.in_bg_callback = true;
    assert!(loop_.do_actions(&actions));
    assert_eq!(loop_.locked.wait.pending.len(), 1);
    assert_eq!(
        loop_.locked.wait.pending[0].slot,
        Some(ActionSlot {
            event: key,
            index: 1
        })
    );
    assert_eq!(input(&loop_), "");
    loop_.in_bg_callback = false;
    loop_.locked.unblock_wait();
    assert!(loop_.run_pending());
    assert_eq!(input(&loop_), "x");
}

#[test]
fn timer_waits_for_acknowledgment() {
    let terminal = terminal(Keymap::from([(BindingEvent::Every(10), actions("put(t)"))]));
    let inbox = take_inbox(&terminal);
    terminal.0.start_timers();
    let next = || match inbox.recv_timeout(Duration::from_secs(1)).unwrap() {
        LoopEvent::Timer {
            interval: 10,
            accepted,
        } => accepted,
        _ => panic!("expected the configured timer"),
    };
    let first = next();
    assert!(matches!(
        inbox.recv_timeout(Duration::from_millis(50)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    first.send(()).unwrap();
    let pending = next();
    terminal.0.channels.stop();
    pending.send(()).unwrap();
    assert!(matches!(
        inbox.recv_timeout(Duration::from_millis(50)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
}
