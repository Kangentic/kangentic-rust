//! What a page asks reaches the app as it was asked, and what the app asks of a pane reaches the browser.

use kangentic_browser_pane::{DialogKind, KeyPress, PermissionKind};

use super::*;

/// An app that says yes to one address, one right and one key, and notes all it is asked.
struct Decides {
    asked: Mutex<Sender<String>>,
}

impl Decides {
    fn note(&self, what: &impl std::fmt::Debug) {
        let _ = lock(&self.asked).send(format!("{what:?}"));
    }
}

impl PaneClient for Decides {
    fn event(&self, _: PaneEvent) {}
    fn navigation(&self, request: &NavigationRequest) -> bool {
        self.note(request);
        request.url == "http://yes/"
    }
    fn permission(&self, request: &PermissionRequest) -> bool {
        self.note(request);
        request.kind == PermissionKind::Microphone
    }
    fn dialog(&self, request: &DialogRequest) -> DialogAnswer {
        self.note(request);
        if request.kind == DialogKind::Prompt {
            let text = format!("{} and more", request.default_text);
            return DialogAnswer::Accept { text };
        }
        DialogAnswer::Dismiss
    }
    fn key(&self, key: &KeyPress) -> bool {
        self.note(key);
        key.control
    }
}

#[tokio::test]
async fn a_page_gets_the_apps_answer_to_what_it_asked() {
    let rig = rig();
    let (asked, was_asked) = channel();
    let (mut decided, _heard) = setup(false, None);
    decided.client = Arc::new(Decides {
        asked: Mutex::new(asked),
    });
    let (_pane, helper, page) = opened(&rig, decided).await;
    let navigation = |url: &str| Question::Navigation {
        url: url.into(),
        is_user_initiated: true,
        is_redirect: false,
    };
    let permission = |kind| Question::Permission {
        url: "http://a/".into(),
        kind,
    };
    let dialog = |kind| Question::Dialog {
        url: "http://a/".into(),
        kind,
        message: "Your name?".into(),
        default_text: "Ann".into(),
    };
    let key = |control| {
        Question::Key(KeyPress {
            virtual_key: 0x57,
            control,
            shift: false,
            alt: !control,
            meta: false,
            is_repeat: false,
        })
    };
    let dialog_said = |kind: &str| {
        format!(
            r#"DialogRequest {{ url: "http://a/", kind: {kind}, message: "Your name?", default_text: "Ann" }}"#
        )
    };
    let key_said = |control: bool| {
        format!(
            "KeyPress {{ virtual_key: 87, control: {control}, shift: false, alt: {}, meta: false, is_repeat: false }}",
            !control
        )
    };
    for (question, answer, said) in [
        (
            navigation("http://yes/"),
            Answer::Yes,
            r#"NavigationRequest { url: "http://yes/", is_user_initiated: true, is_redirect: false }"#
                .to_owned(),
        ),
        (
            navigation("file:///secret"),
            Answer::No,
            r#"NavigationRequest { url: "file:///secret", is_user_initiated: true, is_redirect: false }"#
                .to_owned(),
        ),
        (
            permission(PermissionKind::Microphone),
            Answer::Yes,
            r#"PermissionRequest { url: "http://a/", kind: Microphone }"#.to_owned(),
        ),
        (
            permission(PermissionKind::Camera),
            Answer::No,
            r#"PermissionRequest { url: "http://a/", kind: Camera }"#.to_owned(),
        ),
        (
            dialog(DialogKind::Prompt),
            Answer::Text("Ann and more".into()),
            dialog_said("Prompt"),
        ),
        (
            dialog(DialogKind::BeforeUnload),
            Answer::No,
            dialog_said("BeforeUnload"),
        ),
        (key(true), Answer::Yes, key_said(true)),
        (key(false), Answer::No, key_said(false)),
    ] {
        assert_eq!(helper.ask(page.pane, question), answer, "{said}");
        assert_eq!(next(&was_asked), said);
    }
}

#[tokio::test]
async fn a_link_for_a_tab_of_its_own_opens_with_the_profile_of_its_page_or_not_at_all() {
    let rig = rig();
    let (opener_setup, opener) = setup(true, None);
    let (pane, helper, page) = opened(&rig, opener_setup).await;
    let link = || {
        helper.say(ToApp::Ask {
            ask: 5,
            pane: page.pane,
            question: Question::Link {
                url: "http://a/next".into(),
                is_user_initiated: true,
            },
        });
        // The page waits for nothing, so it hears that at once.
        let ToHelper::Answer { ask: 5, answer } = helper.hear() else {
            panic!("no answer");
        };
        assert_eq!(answer, Answer::No);
        next(&opener.popups)
    };
    let request = link();
    assert_eq!(
        (
            request.url.as_str(),
            request.is_user_initiated,
            request.size
        ),
        ("http://a/next", true, None)
    );
    let opening = request.open(setup(false, None).0);
    let tab = helper.make();
    assert_eq!(tab.url.as_deref(), Some("http://a/next"));
    assert_eq!(tab.folder, page.folder);
    let _tab = opening.await.unwrap();

    let late = link();
    pane.close().await.unwrap();
    assert_eq!(
        late.open(setup(false, None).0).await.err(),
        Some(PaneError::Closed)
    );
}

#[tokio::test]
async fn what_the_app_asks_of_a_page_reaches_the_browser_in_its_order() {
    let rig = rig();
    let (pane, helper, page) = opened(&rig, setup(false, None).0).await;
    let id = page.pane;
    pane.navigate("http://a/").await.unwrap();
    pane.reload().await.unwrap();
    pane.stop().await.unwrap();
    pane.go_back().await.unwrap();
    pane.go_forward().await.unwrap();
    pane.set_muted(true).await.unwrap();
    pane.set_user_agent("Agent/1").await.unwrap();
    pane.window_moved().await.unwrap();
    pane.focus().await.unwrap();
    for expected in [
        ToHelper::Navigate {
            pane: id,
            url: "http://a/".into(),
        },
        ToHelper::Reload { pane: id },
        ToHelper::Stop { pane: id },
        ToHelper::Back { pane: id },
        ToHelper::Forward { pane: id },
        ToHelper::Mute {
            pane: id,
            is_muted: true,
        },
        ToHelper::UserAgent {
            pane: id,
            user_agent: "Agent/1".into(),
        },
        ToHelper::Moved { pane: id },
        ToHelper::Focus { pane: id },
    ] {
        assert_eq!(helper.hear(), expected);
    }
}

#[tokio::test]
async fn a_page_rests_behind_its_picture_until_it_has_drawn_again() {
    let rig = rig();
    let (pane, helper, page) = opened(&rig, setup(false, None).0).await;
    let (id, host) = (page.pane, Host(page.window));
    let at_once = |host| Window::LetsPictureGo(host, Duration::ZERO);
    // The number of the command that the page answers when it has drawn.
    let wakes = || {
        let rests = ToHelper::Rest {
            pane: id,
            rests: false,
        };
        assert_eq!(helper.hear(), rests);
        let (message, body) = next(&helper.heard);
        assert_eq!(message, ToHelper::DevTools { pane: id });
        let command: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(command["method"], "Runtime.evaluate");
        // The answer waits until the page has drawn a frame and begins the next one.
        let (asks, waits) = (
            &command["params"]["expression"],
            &command["params"]["awaitPromise"],
        );
        let frames = asks.as_str().unwrap().matches("requestAnimationFrame(");
        assert_eq!((frames.count(), waits.as_bool()), (2, Some(true)));
        command["id"].as_u64().unwrap()
    };
    let answers = |number: u64, what: &str| {
        let answer = format!(r#"{{"id":{number},{what}}}"#);
        (helper.said)(Said::Message(
            ToApp::DevTools { pane: id },
            answer.into_bytes(),
        ));
    };
    let draws = |number| answers(number, r#""result":{}"#);

    assert_eq!(next(&rig.windows), Window::Shown(host, true));
    // The picture is there before the window is empty.
    pane.rest(true).await.unwrap();
    assert_eq!(next(&rig.windows), Window::KeepsPicture(host));
    assert_eq!(
        helper.hear(),
        ToHelper::Rest {
            pane: id,
            rests: true
        }
    );
    pane.rest(false).await.unwrap();
    let late = Window::LetsPictureGo(host, LONGEST_FIRST_FRAME);
    assert_eq!(next(&rig.windows), late, "a page that hangs is seen too");
    let first = wakes();

    // It rests again before the page has drawn, and that answer takes no picture away.
    pane.rest(true).await.unwrap();
    assert_eq!(next(&rig.windows), Window::KeepsPicture(host));
    assert_eq!(
        helper.hear(),
        ToHelper::Rest {
            pane: id,
            rests: true
        }
    );
    draws(first);
    pane.rest(false).await.unwrap();
    assert_eq!(next(&rig.windows), late);
    // A page that was loaded again has not drawn, and its picture stays for its time.
    answers(wakes(), r#""error":{"code":-32000,"message":"gone"}"#);
    pane.rest(false).await.unwrap();
    assert_eq!(next(&rig.windows), late);
    draws(wakes());
    assert_eq!(next(&rig.windows), at_once(host));
}

#[tokio::test]
async fn a_pane_is_hidden_shown_raised_and_given_its_size_until_it_is_closed() {
    let rig = rig();
    let (pane, helper, page) = opened(&rig, setup(false, None).0).await;
    let host = Host(page.window);
    pane.hide().await.unwrap();
    pane.show().await.unwrap();
    for is_shown in [true, false, true] {
        assert_eq!(next(&rig.windows), Window::Shown(host, is_shown));
    }
    // A pane that only moves keeps its size, and the page hears nothing.
    pane.place(Rect::new(0, 0, 400, 300)).await.unwrap();
    pane.place(Rect::new(0, 0, 500, 320)).await.unwrap();
    assert_eq!(
        helper.hear(),
        ToHelper::Size {
            pane: page.pane,
            width: 500,
            height: 320
        }
    );
    assert_eq!(pane.raise().await, Ok(()));
    rig.system.refuses.store(true, Ordering::Relaxed);
    assert_eq!(pane.raise().await, Err(PaneError::BadWindow));

    pane.close().await.unwrap();
    for answer in [
        pane.hide(),
        pane.show(),
        pane.raise(),
        pane.focus(),
        pane.place(Rect::new(0, 0, 1, 1)),
        pane.cut(Vec::new()),
        pane.set_zoom(1.0),
        pane.navigate("http://a/"),
    ] {
        assert_eq!(answer.await, Err(PaneError::Closed));
    }
    assert_eq!(
        pane.send(None, "A.a", Value::Null).await,
        Err(PaneError::Closed)
    );
    assert_eq!(pane.events(&["A.a"]).await.err(), Some(PaneError::Closed));
}

#[tokio::test]
async fn the_browser_sends_the_events_that_somebody_still_reads() {
    let rig = rig();
    let (pane, helper, page) = opened(&rig, setup(false, None).0).await;
    let listens = || {
        let ToHelper::Listen { pane, mut methods } = helper.hear() else {
            panic!("no list of events");
        };
        assert_eq!(pane, page.pane);
        methods.sort();
        methods
    };
    let says = |event: &str| {
        (helper.said)(Said::Message(
            ToApp::DevTools { pane: page.pane },
            event.as_bytes().to_vec(),
        ));
    };
    let mut one = pane.events(&["A.a", "B.b"]).await.unwrap();
    assert_eq!(listens(), ["A.a", "B.b"]);
    let mut two = pane.events(&["B.b", "C.c"]).await.unwrap();
    // A name that two ask for stands there once.
    assert_eq!(listens(), ["A.a", "B.b", "C.c"]);
    says(r#"{"method":"C.c","params":{"is":1}}"#);
    says(r#"{"method":"B.b","sessionId":"S","params":{"is":2}}"#);
    says(r#"{"method":"D.d","params":{}}"#);
    says(r#"{"method":"B.b","params":{"is":3}}"#);
    let event = two.recv().await.unwrap();
    assert_eq!(
        (&*event.method, event.session, event.params),
        ("C.c", None, json!({"is": 1}))
    );
    for events in [&mut one, &mut two] {
        let event = events.recv().await.unwrap();
        assert_eq!(
            (&*event.method, event.session.as_deref(), event.params),
            ("B.b", Some("S"), json!({"is": 2}))
        );
        // Nobody asked for the one in between.
        let event = events.recv().await.unwrap();
        assert_eq!((&*event.method, event.params), ("B.b", json!({"is": 3})));
    }
    drop(one);
    assert_eq!(listens(), ["B.b", "C.c"]);
    drop(two);
    assert!(listens().is_empty());
}
