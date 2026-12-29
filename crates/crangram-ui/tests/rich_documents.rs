//! Headless UI tests for formatted date badges, inline rich document reader,
//! Markdown rich composer, and editable inline message buttons (`B07`).

#![cfg(feature = "preview")]

mod support;

use std::{cell::RefCell, rc::Rc};

use coroflow::MutableStateFlow;
use crangram_client::{
    ClientCommand, EditableButtonKind, EditableButtonStyle, EditableMessageButton,
    FormattedDateFormat, RichDocumentComposer, RichDocumentReader, RichDocumentSummary,
    RichDocumentsState, TextSpan, TextStyleKind,
};
use crangram_ui::PreviewCommands;
use support::{CHAT, conversation, render, render_commands};

#[test]
fn formatted_date_badge_and_inline_document_reader_flow() {
    let mut snap = conversation();
    snap.active_messages[0].text = "Deploy on Launch Day".into();
    snap.active_messages[0].entities = vec![TextSpan {
        start: 10,
        end: 20,
        kind: TextStyleKind::FormattedDate {
            date: 1_760_100_000,
            format: FormattedDateFormat {
                long_date: true,
                short_time: true,
                ..FormattedDateFormat::default()
            },
        },
    }];
    let msg_id = snap.active_messages[0].id;
    snap.rich_documents = RichDocumentsState {
        active_chat_summaries: vec![RichDocumentSummary {
            message_id: msg_id,
            is_partial: true,
            rtl: false,
            block_count: 3,
            photo_count: 1,
            document_count: 0,
            inline_buttons: vec![],
        }],
        ..RichDocumentsState::default()
    };

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let snapshots = MutableStateFlow::new(snap.clone());
    let commands = PreviewCommands::new(move |cmd| sink.borrow_mut().push(cmd))
        .with_snapshots(snapshots.as_state_flow());
    let mut robot = render_commands(snap.clone(), commands, None);

    robot
        .find_by_tag(&format!("formatted-date-{msg_id}-1760100000"))
        .assert_exists();
    assert!(
        robot
            .find_by_tag(&format!("rich-doc-open-{msg_id}"))
            .click()
    );
    robot.wait_for_motion();
    assert!(sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::OpenRichDocument { chat, message_id }
            if *chat == CHAT && *message_id == msg_id
    )));

    // Push full inline document reader -> verify body, inline button, and Edit button.
    let mut reader_snap = snap;
    reader_snap.rich_documents.open_reader = Some(RichDocumentReader {
        chat: CHAT,
        message_id: msg_id,
        editable: true,
        loading: false,
        is_partial: false,
        rtl: false,
        text: "Full inline specification document".into(),
        entities: vec![],
        block_count: 4,
        photo_count: 1,
        document_count: 1,
        inline_buttons: vec![EditableMessageButton {
            label: "Open Spec".into(),
            kind: EditableButtonKind::Url("https://spec.example.org".into()),
            style: EditableButtonStyle::Primary,
        }],
        error: None,
    });
    snapshots.set(reader_snap);
    robot.wait_for_motion();

    robot.find_by_tag("rich-doc-reader-dialog").assert_exists();
    robot.find_by_tag("rich-doc-inline-btn-0").assert_exists();
    assert!(robot.find_by_tag("rich-doc-reader-edit").click());
    robot.wait_for_motion();
    assert!(sent.borrow().iter().any(|c| matches!(
        c,
        ClientCommand::OpenRichComposer { chat, edit_message_id }
            if *chat == CHAT && *edit_message_id == Some(msg_id)
    )));
}

#[test]
fn rich_document_composer_inserts_date_and_edits_buttons() {
    let mut snap = conversation();
    let msg_id = snap.active_messages[0].id;
    snap.rich_documents = RichDocumentsState {
        composer: Some(RichDocumentComposer {
            chat: CHAT,
            edit_message_id: Some(msg_id),
            initial_markdown: "**Plan**".into(),
            initial_rtl: false,
            initial_buttons: vec![
                EditableMessageButton {
                    label: "Keep".into(),
                    kind: EditableButtonKind::Url("https://keep.example.org".into()),
                    style: EditableButtonStyle::Primary,
                },
                EditableMessageButton {
                    label: "Drop".into(),
                    kind: EditableButtonKind::CopyText("OLD".into()),
                    style: EditableButtonStyle::Default,
                },
            ],
            saving: false,
            error: None,
        }),
        ..RichDocumentsState::default()
    };

    let sent = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&sent);
    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));

    robot
        .find_by_tag("rich-doc-composer-dialog")
        .assert_exists();
    assert!(robot.find_by_tag("rich-doc-rtl-toggle").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("rich-doc-insert-date").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("rich-doc-btn-remove-1").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("rich-doc-composer-submit").click());
    robot.wait_for_motion();

    let cmds = sent.borrow();
    assert!(
        cmds.iter().any(|c| matches!(
            c,
            ClientCommand::EditRichDocument { chat, message_id, draft }
                if *chat == CHAT
                    && *message_id == msg_id
                    && draft.rtl
                    && draft.markdown.contains("tg://date?unix=")
                    && draft.buttons.len() == 1
                    && draft.buttons[0].label == "Keep"
        )),
        "expected EditRichDocument with RTL, date entity, and 1 remaining button; got {cmds:?}"
    );
}
