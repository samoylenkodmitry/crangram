//! Headless UI tests for invite link CRUD and pending join request review (`G06`).

#![cfg(feature = "preview")]

#[path = "support/scroll.rs"]
mod scroll;
mod support;

use std::{cell::RefCell, rc::Rc};

use crangram_client::{
    ChatId, ChatInfoView, ChatInviteLinkView, ChatInvitesState, ClientCommand, JoinRequestDecision,
    PendingJoinRequestView, SharedMediaTab,
};
use scroll::scroll_to;
use support::{conversation, render};

fn group_info(chat: ChatId) -> ChatInfoView {
    ChatInfoView {
        extended: Default::default(),
        history_cleanup: Default::default(),
        chat,
        title: "Rust Core".into(),
        username: None,
        phone: None,
        bio: "Core discussion".into(),
        member_count: Some(12),
        online_count: Some(4),
        common_chats_count: None,
        invite_link: Some("https://t.me/+primary".into()),
        linked_chat_id: None,
        linked_chat_title: None,
        members: vec![],
        blocked: false,
        is_channel: false,
        is_member: true,
        verified: false,
        loading: false,
        active_tab: SharedMediaTab::Media,
        shared_loading: false,
        shared_older: None,
        shared_through: None,
        shared_items: vec![],
        avatar_bytes: None,
        avatar_color: 2,
    }
}

#[test]
fn chat_invites_modal_creates_link_confirms_revoke_and_reviews_join_requests() {
    let commands = Rc::new(RefCell::new(Vec::<ClientCommand>::new()));
    let sink = Rc::clone(&commands);

    let group = ChatId::Group(404);
    let mut snap = conversation();
    snap.chat_info = Some(group_info(group));
    snap.chat_invites = Some(ChatInvitesState {
        chat: group,
        active_links: vec![ChatInviteLinkView {
            link: "https://t.me/+primary".into(),
            title: Some("Main".into()),
            admin_id: 1,
            date: 1_700_000_000,
            expire_date: None,
            usage_limit: Some(10),
            usage: 2,
            requested: 2,
            revoked: false,
            permanent: true,
            request_needed: false,
        }],
        revoked_links: vec![],
        request_page: Some(1),
        request_link: Some("https://t.me/+primary".into()),
        request_query: String::new(),
        pending_requests: vec![PendingJoinRequestView {
            user_id: 801,
            name: "Ada Lovelace".into(),
            username: Some("ada".into()),
            about: None,
            date: 1_700_000_100,
            via_chatlist: false,
        }],
        pending_requests_total: 2,
        has_more_active: true,
        has_more_revoked: false,
        has_more_requests: true,
        loading: false,
        loading_more: false,
        busy: false,
        status_message: None,
        error: None,
    });

    let mut robot = render(snap, move |cmd| sink.borrow_mut().push(cmd));
    robot.find_by_tag("chat-invites-sheet").assert_exists();

    // 1. Create a new link with admin approval (usage limit must clear automatically).
    assert!(robot.find_by_tag("invites-create-toggle").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("invites-title-input").click());
    assert!(robot.shell_mut().on_paste("Beta Testers"));
    assert!(robot.find_by_tag("invites-limit-10").click());
    robot.wait_for_motion();
    assert!(robot.find_by_tag("invites-approval-toggle").click());
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("invites-limit-10").exists());
    assert!(robot.find_by_tag("invites-expire-1d").click());
    robot.wait_for_motion();
    scroll_to(&mut robot, "invites-create-submit", 700.0);
    assert!(robot.find_by_tag("invites-create-submit").click());
    robot.wait_for_motion();
    assert!(
        commands.borrow().iter().any(|cmd| matches!(
            cmd,
            ClientCommand::CreateInviteLink(spec)
                if spec.chat == group
                    && spec.title.as_deref() == Some("Beta Testers")
                    && spec.request_needed
                    && spec.usage_limit.is_none()
                    && spec.expire_date.is_some()
        )),
        "expected CreateInviteLink: {:?}",
        commands.borrow()
    );

    // 2. Form collapses after submit; revoke active link with 2-step confirmation.
    scroll_to(&mut robot, "invite-revoke-0", 700.0);
    assert!(robot.find_by_tag("invite-revoke-0").click());
    robot.wait_for_motion();
    assert!(
        !commands
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::EditInviteLink(_)))
    );
    assert!(robot.find_by_text("Confirm Revoke").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::EditInviteLink(spec)
            if spec.link == "https://t.me/+primary" && spec.revoke
    )));

    // 2b. Load more active links dispatches LoadMoreInviteLinks via ChatInvitesViewModel.
    scroll_to(&mut robot, "invites-load-more-active", 700.0);
    assert!(robot.find_by_tag("invites-load-more-active").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadMoreInviteLinks {
            chat,
            revoked: false,
        } if *chat == group
    )));

    // The action on a link and its bulk confirmation must name the same queue.
    scroll_to(&mut robot, "invite-review-0", 700.0);
    assert!(robot.find_by_tag("invite-review-0").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(cmd,
        ClientCommand::ReviewInviteRequests { chat, link: Some(link) }
        if *chat == group && link == "https://t.me/+primary"
    )));
    assert!(!robot.find_by_tag("join-request-search").exists());
    assert!(robot.find_by_tag("join-requests-decline-all").click());
    robot.wait_for_motion();
    robot.find_by_text("Decline all 2 pending requests for this link? You loaded 1 of 2. This includes all pages.").assert_exists();
    assert!(robot.find_by_text("Confirm Decline All").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(cmd,
        ClientCommand::DecideAllJoinRequests { chat, link: Some(link), decision: JoinRequestDecision::Decline, review }
        if *chat == group && link == "https://t.me/+primary" && review.total == 2 && review.loaded == 1
    )));
    robot.wait_for_motion();
    assert!(robot.find_by_tag("join-request-approve-801").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::DecideJoinRequest {
            chat,
            user_id: 801,
            decision: JoinRequestDecision::Approve,
        } if *chat == group
    )));
    assert!(robot.find_by_tag("invites-load-more-requests").click());
    robot.wait_for_motion();
    assert!(commands.borrow().iter().any(|cmd| matches!(
        cmd,
        ClientCommand::LoadMoreJoinRequests { chat } if *chat == group
    )));
}

#[test]
fn join_request_search_hides_old_results_and_bulk_actions_while_filtering() {
    let time = Rc::new(coroflow::TestScheduler::new());
    let group = ChatId::Group(414);
    let mut snap = conversation();
    snap.chat_info = Some(group_info(group));
    let mut invites = ChatInvitesState::for_chat(group);
    invites.pending_requests.push(PendingJoinRequestView {
        user_id: 809,
        name: "Unfiltered".into(),
        username: None,
        about: None,
        date: 1_700_000_000,
        via_chatlist: false,
    });
    invites.request_page = Some(1);
    invites.pending_requests_total = 1;
    snap.chat_invites = Some(invites.clone());
    let events = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&events);
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let preview = crangram_ui::PreviewCommands::new(move |cmd| log.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), preview, Some(Rc::clone(&time)));
    robot.set_viewport(320, 640);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("invites-tab-requests").click());
    time.run_current();
    robot.wait_for_idle();
    assert!(robot.find_by_tag("join-request-approve-809").exists());
    assert!(robot.find_by_tag("join-requests-approve-all").click());
    robot.wait_for_idle();
    robot.find_by_text("Confirm Approve All").assert_exists();
    invites.request_page = Some(2);
    snap.chat_invites = Some(invites.clone());
    updates.set(snap.clone());
    time.run_current();
    robot.wait_for_idle();
    assert!(!robot.find_by_text("Confirm Approve All").exists());
    assert!(robot.find_by_tag("join-requests-approve-all").click());
    robot.wait_for_idle();
    assert!(robot.find_by_tag("join-request-search").click());
    assert!(robot.shell_mut().on_paste(" Ада "));
    time.run_current();
    robot.wait_for_idle();
    assert!(!robot.find_by_tag("join-request-approve-809").exists());
    assert!(!robot.find_by_text("Confirm Approve All").exists());
    assert!(!events.borrow().iter().any(
        |cmd| matches!(cmd, ClientCommand::SearchJoinRequests { query, .. } if !query.is_empty())
    ));
    time.advance_until_idle();
    robot.wait_for_idle();
    assert!(events.borrow().iter().any(|cmd| matches!(cmd,
        ClientCommand::SearchJoinRequests { chat, query } if *chat == group && query == "Ада"
    )));
    let original = invites.clone();
    invites.request_query = "Ада".into();
    invites.pending_requests[0].name = "Ада".into();
    invites.pending_requests[0].user_id = 810;
    snap.chat_invites = Some(invites);
    updates.set(snap.clone());
    time.run_current();
    robot.wait_for_idle();
    assert!(!robot.find_by_tag("join-requests-approve-all").exists());
    assert!(!robot.find_by_tag("join-requests-decline-all").exists());
    assert!(robot.find_by_tag("join-request-approve-810").click());
    assert!(events.borrow().iter().any(|cmd| matches!(cmd,
        ClientCommand::DecideJoinRequest { chat, user_id: 810, decision: JoinRequestDecision::Approve } if *chat == group
    )));
    events.borrow_mut().clear();
    assert!(robot.find_by_tag("clear-search").click());
    time.run_current();
    robot.wait_for_idle();
    assert!(!robot.find_by_tag("join-request-approve-810").exists());
    assert!(events.borrow().iter().any(|cmd| matches!(cmd,
        ClientCommand::SearchJoinRequests { chat, query } if *chat == group && query.is_empty()
    )));
    snap.chat_invites = Some(original);
    updates.set(snap);
    time.run_current();
    robot.wait_for_idle();
    assert!(robot.find_by_tag("join-requests-approve-all").exists());
    assert!(!robot.find_by_text("Confirm Approve All").exists());
}

#[test]
fn join_request_search_can_reach_page_two_and_approve_its_last_row_on_a_phone() {
    let chat = ChatId::Group(415);
    let mut snap = conversation();
    snap.chat_info = Some(group_info(chat));
    let mut page = ChatInvitesState::for_chat(chat);
    page.request_query = "Ada".into();
    page.has_more_requests = true;
    page.request_page = Some(1);
    page.pending_requests_total = 51;
    let request = |user_id| PendingJoinRequestView {
        user_id,
        name: format!("Ada {user_id}"),
        username: None,
        about: None,
        date: 1_700_000_000,
        via_chatlist: false,
    };
    page.pending_requests = (1..=50).map(request).collect();
    snap.chat_invites = Some(page.clone());
    let events = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&events);
    let updates = coroflow::MutableStateFlow::new(snap.clone());
    let preview = crangram_ui::PreviewCommands::new(move |cmd| log.borrow_mut().push(cmd))
        .with_snapshots(updates.as_state_flow());
    let mut robot = support::render_commands(snap.clone(), preview, None);
    robot.set_viewport(320, 568);
    robot.wait_for_motion();
    assert!(robot.find_by_tag("invites-tab-requests").click());
    robot.wait_for_motion();

    let reveal = |robot: &mut support::Robot, tag: &str| {
        let center = robot
            .find_by_tag("chat-invites-sheet")
            .center()
            .expect("sheet");
        let button = robot.find_by_tag(tag).center().expect("action");
        robot.mouse_move(center.x, center.y);
        robot.shell_mut().pointer_scrolled(0.0, center.y - button.y);
        robot.wait_for_motion();
        let visible = robot.find_by_tag(tag).bounds().expect("visible action");
        assert!(
            visible.y >= 0.0 && visible.y + visible.height <= 568.0,
            "{visible:?}"
        );
        assert!(robot.find_by_tag(tag).click());
        robot.wait_for_motion();
    };
    reveal(&mut robot, "invites-load-more-requests");
    assert!(events.borrow().iter().any(
        |cmd| matches!(cmd, ClientCommand::LoadMoreJoinRequests { chat: target } if *target == chat)
    ));
    page.pending_requests.push(request(51));
    page.has_more_requests = false;
    snap.chat_invites = Some(page);
    updates.set(snap);
    robot.wait_for_motion();
    assert!(!robot.find_by_tag("invites-load-more-requests").exists());
    reveal(&mut robot, "join-request-approve-51");
    assert!(
        events
            .borrow()
            .iter()
            .any(|cmd| matches!(cmd, ClientCommand::DecideJoinRequest {
        chat: target, user_id: 51, decision: JoinRequestDecision::Approve,
    } if *target == chat))
    );
}
