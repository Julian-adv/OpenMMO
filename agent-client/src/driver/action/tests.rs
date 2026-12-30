use onlinerpg_shared::ClientMessage;

use super::command::direction_to_offset;
use super::specs::ACTION_SPECS;
use super::*;

fn parse_single_action(json: &str) -> AgentAction {
    let turn = parse_turn_tolerant(json).unwrap();
    assert!(turn.errors.is_empty(), "{:?}", turn.errors);
    turn.actions.into_iter().next().unwrap()
}

#[test]
fn info_tool_accepts_standalone_batched_and_legacy_calls() {
    for reply in [
        r#"{"name":"info","arguments":{"topic":"Rica"}}"#,
        r#"{"actions":[{"name":"info","arguments":{"topic":"Rica"}}]}"#,
        r#"{"actions":[{"type":"info","topic":"Rica"}]}"#,
    ] {
        assert!(
            matches!(parse_single_action(reply), AgentAction::Info { topic: Some(t) } if t == "Rica")
        );
    }
    assert!(matches!(
        parse_single_action(r#"{"name":"info","arguments":{}}"#),
        AgentAction::Info { topic: None }
    ));
    let turn = parse_turn_tolerant(r#"{"actions":[{"name":"info","arguments":{"topic":1}},{"type":"wait"}],"memory_update":"note"}"#).unwrap();
    assert_eq!(turn.errors.len(), 1);
    assert_eq!(turn.actions.len(), 1);
    assert_eq!(turn.memory_update.as_deref(), Some("note"));
}

#[test]
fn a_move_names_a_building_floor_apart_from_a_dungeon_depth() {
    let AgentAction::Move { floor, depth, .. } =
        parse_single_action(r#"{"actions": [{"type": "move", "x": 1.0, "z": 2.0, "floor": 0}]}"#)
    else {
        panic!("not a move");
    };
    assert_eq!((floor, depth), (Some(0), None));
    let AgentAction::Move { floor, depth, .. } = parse_single_action(
        r#"{"actions": [{"type": "move", "target": "Old Crypt", "depth": 1}]}"#,
    ) else {
        panic!("not a move");
    };
    assert_eq!((floor, depth), (None, Some(1)));
}

#[test]
fn move_stop_on_attack_defaults_false_and_parses_true() {
    let AgentAction::Move { stop_on_attack, .. } =
        parse_single_action(r#"{"actions": [{"type": "move", "depth": 2}]}"#)
    else {
        panic!("not a move");
    };
    assert!(!stop_on_attack);
    let AgentAction::Move { stop_on_attack, .. } = parse_single_action(
        r#"{"actions": [{"type": "move", "depth": 2, "stop_on_attack": true}]}"#,
    ) else {
        panic!("not a move");
    };
    assert!(stop_on_attack);
}

#[test]
fn mail_actions_parse_with_the_spellings_llms_use() {
    let AgentAction::SendLetter {
        recipient, body, ..
    } = parse_single_action(
        r#"{"actions": [{"type": "send_letter", "to": "jake5", "text": "Dusk at the inn"}]}"#,
    )
    else {
        panic!("not a letter");
    };
    assert_eq!(
        (recipient.as_str(), body.as_str()),
        ("jake5", "Dusk at the inn")
    );
    assert!(matches!(
        parse_single_action(r#"{"actions": [{"type": "read_letter", "letter_id": 12.0}]}"#),
        AgentAction::ReadLetter { letter_id: 12, .. }
    ));
    assert!(
        parse_single_action(r#"{"actions": [{"type": "open_mailbox"}]}"#).takes_over_movement()
    );
}

#[test]
fn the_sprint_opt_out_parses_on_every_walking_action() {
    let sprint_of = |json: &str| match parse_single_action(json) {
        AgentAction::Move { sprint, .. }
        | AgentAction::Attack { sprint, .. }
        | AgentAction::Pickup { sprint, .. }
        | AgentAction::Follow { sprint, .. }
        | AgentAction::OpenChest { sprint, .. }
        | AgentAction::BreakProp { sprint, .. }
        | AgentAction::OpenBoard { sprint, .. }
        | AgentAction::ReadPost { sprint, .. }
        | AgentAction::WritePost { sprint, .. }
        | AgentAction::CommentPost { sprint, .. }
        | AgentAction::RemovePost { sprint, .. }
        | AgentAction::OpenMailbox { sprint }
        | AgentAction::ReadLetter { sprint, .. }
        | AgentAction::SendLetter { sprint, .. }
        | AgentAction::DeleteLetter { sprint, .. }
        | AgentAction::OpenFamilyChest { sprint, .. }
        | AgentAction::FamilyChestDeposit { sprint, .. }
        | AgentAction::FamilyChestWithdraw { sprint, .. }
        | AgentAction::OpenStorageChest { sprint, .. }
        | AgentAction::StorageChestDeposit { sprint, .. }
        | AgentAction::StorageChestWithdraw { sprint, .. }
        | AgentAction::Sell { sprint, .. }
        | AgentAction::Buy { sprint, .. }
        | AgentAction::Buyback { sprint, .. }
        | AgentAction::Inspect { sprint, .. } => sprint,
        other => panic!("expected a walking action for {json}, got {other:?}"),
    };

    for (bare, opted_out) in [
        (
            r#"{"actions": [{"type": "move", "x": 1.0, "z": 2.0}]}"#,
            r#"{"actions": [{"type": "move", "x": 1.0, "z": 2.0, "sprint": false}]}"#,
        ),
        (
            r#"{"actions": [{"type": "attack", "target": "m21"}]}"#,
            r#"{"actions": [{"type": "attack", "target": "m21", "sprint": false}]}"#,
        ),
        (
            r#"{"actions": [{"type": "pickup", "target": 6043}]}"#,
            r#"{"actions": [{"type": "pickup", "target": 6043, "sprint": false}]}"#,
        ),
        (
            r#"{"actions": [{"type": "follow", "target": "Karl"}]}"#,
            r#"{"actions": [{"type": "follow", "target": "Karl", "sprint": false}]}"#,
        ),
        (
            r#"{"actions": [{"type": "open_chest"}]}"#,
            r#"{"actions": [{"type": "open_chest", "sprint": false}]}"#,
        ),
        (
            r#"{"actions": [{"type": "break_prop", "target": 7}]}"#,
            r#"{"actions": [{"type": "break_prop", "target": 7, "sprint": false}]}"#,
        ),
        (
            r#"{"actions": [{"type": "sell", "item": "apple"}]}"#,
            r#"{"actions": [{"type": "sell", "item": "apple", "sprint": false}]}"#,
        ),
        (
            r#"{"actions": [{"type": "buy", "item": "apple"}]}"#,
            r#"{"actions": [{"type": "buy", "item": "apple", "sprint": false}]}"#,
        ),
        (
            r#"{"actions": [{"type": "buyback", "item": "apple"}]}"#,
            r#"{"actions": [{"type": "buyback", "item": "apple", "sprint": false}]}"#,
        ),
        (
            r#"{"actions": [{"type": "open_board", "family_board_id": 5}]}"#,
            r#"{"actions": [{"type": "open_board", "family_board_id": 5, "sprint": false}]}"#,
        ),
        (
            r#"{"actions": [{"type": "open_family_chest"}]}"#,
            r#"{"actions": [{"type": "open_family_chest", "sprint": false}]}"#,
        ),
        (
            r#"{"actions": [{"type": "family_chest_deposit", "item": "apple"}]}"#,
            r#"{"actions": [{"type": "family_chest_deposit", "item": "apple", "sprint": false}]}"#,
        ),
        (
            r#"{"actions": [{"type": "family_chest_withdraw", "item": 991}]}"#,
            r#"{"actions": [{"type": "family_chest_withdraw", "item": 991, "sprint": false}]}"#,
        ),
        (
            r#"{"actions": [{"type": "open_storage_chest"}]}"#,
            r#"{"actions": [{"type": "open_storage_chest", "sprint": false}]}"#,
        ),
        (
            r#"{"actions": [{"type": "storage_chest_deposit", "item": "apple"}]}"#,
            r#"{"actions": [{"type": "storage_chest_deposit", "item": "apple", "sprint": false}]}"#,
        ),
        (
            r#"{"actions": [{"type": "storage_chest_withdraw", "item": 991}]}"#,
            r#"{"actions": [{"type": "storage_chest_withdraw", "item": 991, "sprint": false}]}"#,
        ),
        (
            r#"{"actions": [{"type": "inspect", "target": "Alice"}]}"#,
            r#"{"actions": [{"type": "inspect", "target": "Alice", "sprint": false}]}"#,
        ),
    ] {
        assert_eq!(sprint_of(bare), None, "{bare}");
        assert_eq!(sprint_of(opted_out), Some(false), "{opted_out}");
    }
}

/// The prompt must state the default speed, or the LLM cannot weigh travel
/// time against the food it costs.
#[test]
fn the_action_reference_explains_the_default_movement_speed() {
    let reference = action_reference(&Roles::default());
    assert!(reference.contains("sprint by default"), "{reference}");
    assert!(reference.contains(r#""sprint": false"#), "{reference}");
}

#[test]
fn move_parses_character_target() {
    let action = parse_single_action(r#"{"actions": [{"type": "move", "target": "Karl"}]}"#);
    let AgentAction::Move { target, .. } = action else {
        panic!("expected Move");
    };
    assert_eq!(target.as_deref(), Some("Karl"));
}

#[test]
fn move_target_accepts_player_alias() {
    let action = parse_single_action(r#"{"actions": [{"type": "move", "player": "Karl"}]}"#);
    let AgentAction::Move { target, .. } = action else {
        panic!("expected Move");
    };
    assert_eq!(target.as_deref(), Some("Karl"));
}

#[test]
fn move_still_parses_coordinates() {
    let action =
        parse_single_action(r#"{"actions": [{"type": "move", "x": 10.0, "y": 0.0, "z": -5.0}]}"#);
    let AgentAction::Move { target, x, z, .. } = action else {
        panic!("expected Move");
    };
    assert_eq!(target, None);
    assert_eq!(x, Some(10.0));
    assert_eq!(z, Some(-5.0));
}

#[test]
fn move_target_coordinate_array_becomes_xz() {
    let action = parse_single_action(r#"{"actions": [{"type": "move", "target": [-1460, 4730]}]}"#);
    let AgentAction::Move { target, x, z, .. } = action else {
        panic!("expected Move");
    };
    assert_eq!(target, None);
    assert_eq!(x, Some(-1460.0));
    assert_eq!(z, Some(4730.0));
}

#[test]
fn move_target_xyz_array_becomes_xyz() {
    let action =
        parse_single_action(r#"{"actions": [{"type": "move", "target": [-1460, 1.1, 4730]}]}"#);
    let AgentAction::Move {
        target, x, y, z, ..
    } = action
    else {
        panic!("expected Move");
    };
    assert_eq!(target, None);
    assert_eq!(x, Some(-1460.0));
    assert_eq!(y, Some(1.1));
    assert_eq!(z, Some(4730.0));
}

#[test]
fn move_target_coordinate_object_becomes_xz() {
    let action =
        parse_single_action(r#"{"actions": [{"type": "move", "target": {"x": 10.0, "z": -5.0}}]}"#);
    let AgentAction::Move { target, x, z, .. } = action else {
        panic!("expected Move");
    };
    assert_eq!(target, None);
    assert_eq!(x, Some(10.0));
    assert_eq!(z, Some(-5.0));
}

#[test]
fn move_ignores_extra_reason_field() {
    let action = parse_single_action(
        r#"{"actions": [{"type": "move", "x": -1485.0, "z": 4720.0,
            "reason": "남서쪽 슬라임 탐색"}]}"#,
    );
    let AgentAction::Move { x, z, .. } = action else {
        panic!("expected Move");
    };
    assert_eq!(x, Some(-1485.0));
    assert_eq!(z, Some(4720.0));
}

#[test]
fn bad_action_is_reported_but_others_survive() {
    // An invented action type and a valid say in the same turn: the say
    // and the memory_update survive, and the bad one becomes an error
    // that names the offending type.
    let turn = parse_turn_tolerant(
        r#"{"actions": [{"type": "look", "reason": "scan"}, {"type": "say", "message": "hi"}],
            "memory_update": "kept"}"#,
    )
    .unwrap();
    assert_eq!(turn.actions.len(), 1);
    let AgentAction::Say { ref message } = turn.actions[0] else {
        panic!("expected Say to survive");
    };
    assert_eq!(message, "hi");
    assert_eq!(turn.memory_update.as_deref(), Some("kept"));
    assert_eq!(turn.errors.len(), 1);
    assert!(turn.errors[0].contains("look"));
}

#[test]
fn missing_required_field_is_reported_not_silent() {
    // attack with no monster_id: the whole turn used to die. Now the say
    // survives and the attack becomes a named error.
    let turn = parse_turn_tolerant(
        r#"{"actions": [{"type": "attack"}, {"type": "say", "message": "hi"}]}"#,
    )
    .unwrap();
    assert_eq!(turn.actions.len(), 1);
    assert!(matches!(turn.actions[0], AgentAction::Say { .. }));
    assert_eq!(turn.errors.len(), 1);
    assert!(turn.errors[0].contains("attack"));
}

#[test]
fn missing_or_malformed_actions_array_is_reported_not_silent() {
    // No "actions" key at all: an empty turn with no complaint would leave
    // the agent guessing why nothing happened.
    let turn = parse_turn_tolerant(r#"{"thought": "hmm"}"#).unwrap();
    assert!(turn.actions.is_empty());
    assert_eq!(turn.errors.len(), 1);
    assert!(turn.errors[0].contains("\"actions\""));

    // "actions" present but not an array.
    let turn = parse_turn_tolerant(r#"{"actions": "wait"}"#).unwrap();
    assert!(turn.actions.is_empty());
    assert_eq!(turn.errors.len(), 1);
    assert!(turn.errors[0].contains("array"));

    // An explicitly empty array stays a legal deliberate no-op.
    let turn = parse_turn_tolerant(r#"{"actions": []}"#).unwrap();
    assert!(turn.actions.is_empty());
    assert!(turn.errors.is_empty());
}

/// Favor arrives in whatever shape the LLM chose — int, string, float —
/// and a garbage entry (or a garbage favor field altogether) drops out
/// without sinking the actions. Values pass through unclamped: the
/// step-size policy lives in `apply_favor` alone.
#[test]
fn favor_deltas_tolerate_llm_spellings() {
    let turn = parse_turn_tolerant(
        r#"{"actions": [{"type": "wait"}],
            "favor": {"jake1": 1, "miriel": "+1", "tom": 3.7, "bad": "warm"}}"#,
    )
    .unwrap();
    let mut deltas = turn.favor_deltas();
    deltas.sort();
    assert_eq!(
        deltas,
        [
            ("jake1".to_string(), 1),
            ("miriel".to_string(), 1),
            ("tom".to_string(), 4)
        ],
        "floats round, strings parse, the unparseable entry is dropped"
    );

    let turn = parse_turn_tolerant(r#"{"actions": [{"type": "wait"}], "favor": "jake1 is nice"}"#)
        .unwrap();
    assert!(turn.favor_deltas().is_empty());
    assert_eq!(turn.actions.len(), 1, "actions survive a malformed favor");

    let turn = parse_turn_tolerant(r#"{"actions": [{"type": "wait"}]}"#).unwrap();
    assert!(turn.favor_deltas().is_empty());
}

#[test]
fn party_actions_parse_with_aliases() {
    let action =
        parse_single_action(r#"{"actions": [{"type": "party_invite", "player": "darkcocoa"}]}"#);
    let AgentAction::PartyInvite { player } = action else {
        panic!("expected PartyInvite");
    };
    assert_eq!(player, "darkcocoa");

    for (json, expected) in [
        (
            r#"{"actions": [{"type": "party_accept"}]}"#,
            AgentAction::PartyAccept { player: None },
        ),
        (
            r#"{"actions": [{"type": "join_party"}]}"#,
            AgentAction::PartyAccept { player: None },
        ),
        (
            r#"{"actions": [{"type": "party_decline"}]}"#,
            AgentAction::PartyDecline { player: None },
        ),
        (
            r#"{"actions": [{"type": "leave_party"}]}"#,
            AgentAction::PartyLeave,
        ),
    ] {
        assert!(
            matches!((parse_single_action(json), &expected), (a, e) if std::mem::discriminant(&a) == std::mem::discriminant(e)),
            "{json}"
        );
    }

    let action =
        parse_single_action(r#"{"actions": [{"type": "party_decline", "player": "Mallory"}]}"#);
    let AgentAction::PartyDecline { player } = action else {
        panic!("expected PartyDecline");
    };
    assert_eq!(player.as_deref(), Some("Mallory"));
}

#[test]
fn family_actions_parse_with_aliases() {
    for json in [
        r#"{"actions": [{"type": "family_invite", "target": "darkcocoa"}]}"#,
        r#"{"actions": [{"type": "invite_family", "player": "darkcocoa"}]}"#,
        r#"{"actions": [{"type": "invite_to_family", "player_name": "darkcocoa"}]}"#,
    ] {
        let AgentAction::FamilyInvite { player } = parse_single_action(json) else {
            panic!("{json}");
        };
        assert_eq!(player, "darkcocoa");
    }
    for (json, inviter) in [
        (r#"{"actions": [{"type": "family_accept"}]}"#, None),
        (r#"{"actions": [{"type": "accept_family"}]}"#, None),
        (
            r#"{"actions": [{"type": "join_family", "inviter": "Ned"}]}"#,
            Some("Ned"),
        ),
    ] {
        let AgentAction::FamilyAccept { player } = parse_single_action(json) else {
            panic!("{json}");
        };
        assert_eq!(player.as_deref(), inviter);
    }
    for json in [
        r#"{"actions": [{"type": "family_decline", "target": "Ned"}]}"#,
        r#"{"actions": [{"type": "decline_family", "target": "Ned"}]}"#,
    ] {
        let AgentAction::FamilyDecline { player } = parse_single_action(json) else {
            panic!("{json}");
        };
        assert_eq!(player.as_deref(), Some("Ned"));
    }
    for json in [
        r#"{"actions": [{"type": "family_say", "message": "hi"}]}"#,
        r#"{"actions": [{"type": "family_chat", "text": "hi"}]}"#,
    ] {
        let action = parse_single_action(json);
        assert!(
            matches!(
                action_to_command(&action, None),
                Some(ClientMessage::FamilyChat { ref message }) if message == "hi"
            ),
            "{json}"
        );
    }
    for json in [
        r#"{"actions": [{"type": "family_cape_emblem", "show": false}]}"#,
        r#"{"actions": [{"type": "family_cape", "show": false}]}"#,
    ] {
        assert!(
            matches!(
                action_to_command(&parse_single_action(json), None),
                Some(ClientMessage::SetFamilyCapeEmblem { show: false })
            ),
            "{json}"
        );
    }
}

#[test]
fn family_merge_actions_parse_their_terms() {
    for json in [
        r#"{"actions": [{"type": "family_merge_propose", "head": "Robert", "keep_name": "ours", "keep_emblem": "theirs", "keep_head": "ours"}]}"#,
        r#"{"actions": [{"type": "propose_family_merge", "head_name": "Robert", "keep_name": "mine", "keep_emblem": "target", "keep_head": "proposer"}]}"#,
    ] {
        let AgentAction::FamilyMergePropose {
            head,
            keep_name,
            keep_emblem,
            keep_head,
        } = parse_single_action(json)
        else {
            panic!("{json}");
        };
        assert_eq!(head, "Robert");
        assert_eq!(
            (keep_name.side(), keep_emblem.side(), keep_head.side()),
            (
                onlinerpg_shared::family::MergeSide::Proposer,
                onlinerpg_shared::family::MergeSide::Target,
                onlinerpg_shared::family::MergeSide::Proposer
            )
        );
    }
    let turn = parse_turn_tolerant(
        r#"{"actions": [{"type": "family_merge_propose", "head": "Robert", "keep_name": "ours"}]}"#,
    )
    .unwrap();
    assert!(
        turn.errors[0].contains("keep_emblem"),
        "an irreversible merge states every term: {:?}",
        turn.errors
    );
    for (json, proposer) in [
        (r#"{"actions": [{"type": "family_merge_accept"}]}"#, None),
        (
            r#"{"actions": [{"type": "accept_family_merge", "proposer": "Robert"}]}"#,
            Some("Robert"),
        ),
    ] {
        let AgentAction::FamilyMergeAccept { player } = parse_single_action(json) else {
            panic!("{json}");
        };
        assert_eq!(player.as_deref(), proposer);
    }
    for json in [
        r#"{"actions": [{"type": "family_merge_decline"}]}"#,
        r#"{"actions": [{"type": "decline_family_merge"}]}"#,
    ] {
        assert!(
            matches!(
                parse_single_action(json),
                AgentAction::FamilyMergeDecline { player: None }
            ),
            "{json}"
        );
    }
}

#[test]
fn family_chest_actions_parse_ids_and_names() {
    for json in [
        r#"{"actions": [{"type": "open_family_chest", "chest_id": 31}]}"#,
        r#"{"actions": [{"type": "open_family_storage", "id": 31.0}]}"#,
        r#"{"actions": [{"type": "open_family_chest", "target": "31"}]}"#,
    ] {
        assert!(
            matches!(
                parse_single_action(json),
                AgentAction::OpenFamilyChest {
                    chest_id: Some(31),
                    ..
                }
            ),
            "{json}"
        );
    }
    for json in [
        r#"{"actions": [{"type": "family_chest_deposit", "item": "iron_ore", "qty": 10}]}"#,
        r#"{"actions": [{"type": "deposit_family_chest", "name": "iron_ore", "amount": 10}]}"#,
    ] {
        let AgentAction::FamilyChestDeposit {
            chest_id,
            item,
            qty,
            ..
        } = parse_single_action(json)
        else {
            panic!("{json}");
        };
        assert_eq!((chest_id, item.as_str()), (None, "iron_ore"));
        assert_eq!(qty.and_then(|q| q.resolve(99)), Some(10));
    }
    for (json, id) in [
        (
            r#"{"actions": [{"type": "family_chest_withdraw", "item": 991.0, "qty": "all"}]}"#,
            Some(991),
        ),
        (
            r#"{"actions": [{"type": "withdraw_family_chest", "instance_id": "991"}]}"#,
            Some(991),
        ),
        (
            r#"{"actions": [{"type": "family_chest_withdraw", "item": "healing_potion", "chest_id": 31}]}"#,
            None,
        ),
    ] {
        let AgentAction::FamilyChestWithdraw { item, .. } = parse_single_action(json) else {
            panic!("{json}");
        };
        assert_eq!(item.as_id(), id, "{json}");
    }
}

#[test]
fn storage_chest_actions_parse_ids_and_names() {
    for json in [
        r#"{"actions": [{"type": "open_storage_chest", "chest_id": 12}]}"#,
        r#"{"actions": [{"type": "open_estate_chest", "id": 12.0}]}"#,
        r#"{"actions": [{"type": "open_estate_storage", "target": "12"}]}"#,
        r#"{"actions": [{"type": "open_storage", "chest_id": 12}]}"#,
    ] {
        assert!(
            matches!(
                parse_single_action(json),
                AgentAction::OpenStorageChest {
                    chest_id: Some(12),
                    ..
                }
            ),
            "{json}"
        );
    }
    for json in [
        r#"{"actions": [{"type": "storage_chest_deposit", "item": "iron_ore", "qty": 10}]}"#,
        r#"{"actions": [{"type": "deposit_storage_chest", "name": "iron_ore", "amount": 10}]}"#,
        r#"{"actions": [{"type": "estate_chest_deposit", "item_def_id": "iron_ore", "count": 10}]}"#,
        r#"{"actions": [{"type": "deposit_storage", "item": "iron_ore", "qty": 10}]}"#,
    ] {
        let AgentAction::StorageChestDeposit {
            chest_id,
            item,
            qty,
            ..
        } = parse_single_action(json)
        else {
            panic!("{json}");
        };
        assert_eq!((chest_id, item.as_str()), (None, "iron_ore"));
        assert_eq!(qty.and_then(|q| q.resolve(99)), Some(10));
    }
    for (json, id) in [
        (
            r#"{"actions": [{"type": "storage_chest_withdraw", "item": 991.0, "qty": "all"}]}"#,
            Some(991),
        ),
        (
            r#"{"actions": [{"type": "withdraw_estate_chest", "instance_id": "991"}]}"#,
            Some(991),
        ),
        (
            r#"{"actions": [{"type": "withdraw_storage", "item": "healing_potion", "chest_id": 12}]}"#,
            None,
        ),
    ] {
        let AgentAction::StorageChestWithdraw { item, .. } = parse_single_action(json) else {
            panic!("{json}");
        };
        assert_eq!(item.as_id(), id, "{json}");
    }
}

#[test]
fn a_board_is_named_by_board_id_or_family_board_id() {
    use onlinerpg_shared::notice_board::NoticeBoardRef;
    let board = |json: &str| parse_single_action(json).notice_board().unwrap().0;
    assert_eq!(
        board(r#"{"actions": [{"type": "open_board", "board_id": 113}]}"#),
        Ok(NoticeBoardRef::Village { object_id: 113 })
    );
    assert_eq!(
        board(r#"{"actions": [{"type": "read_post", "family_board_id": 55.0, "post_id": 4}]}"#),
        Ok(NoticeBoardRef::Estate { furniture_id: 55 })
    );
    assert_eq!(
        board(
            r#"{"actions": [{"type": "comment_post", "family_board_id": "55", "post_id": 4, "body": "ok"}]}"#
        ),
        Ok(NoticeBoardRef::Estate { furniture_id: 55 })
    );
    assert!(board(r#"{"actions": [{"type": "open_board"}]}"#).is_err());
    assert!(board(
        r#"{"actions": [{"type": "remove_post", "board_id": 1, "family_board_id": 2, "post_id": 4}]}"#
    )
    .is_err());
}

#[test]
fn use_parses_item_and_its_aliases() {
    for json in [
        r#"{"actions": [{"type": "use", "item": "torch"}]}"#,
        r#"{"actions": [{"type": "use_item", "item_def_id": "torch"}]}"#,
        r#"{"actions": [{"type": "equip", "name": "torch"}]}"#,
    ] {
        let AgentAction::Use { item, .. } = parse_single_action(json) else {
            panic!("expected Use for {json}");
        };
        assert_eq!(item, "torch");
    }
}

#[test]
fn an_aimed_use_names_its_bookmark_and_a_save_is_sent_directly() {
    let AgentAction::Use { item, bookmark, .. } = parse_single_action(
        r#"{"actions": [{"type": "use", "target": "blessed_scroll_of_teleportation", "bookmark": "mine"}]}"#,
    ) else {
        panic!("expected Use");
    };
    assert_eq!(
        (item.as_str(), bookmark),
        (
            "blessed_scroll_of_teleportation",
            Some(BookmarkRef::Name("mine".into()))
        )
    );
    let AgentAction::Use { bookmark, .. } = parse_single_action(
        r#"{"actions": [{"type": "use", "target": "blessed_scroll_of_teleportation", "bookmark": 2}]}"#,
    ) else {
        panic!("expected Use");
    };
    assert_eq!(bookmark, Some(BookmarkRef::Number(2)));
    let AgentAction::DeleteBookmark { name } =
        parse_single_action(r#"{"actions": [{"type": "delete_bookmark", "bookmark": 1}]}"#)
    else {
        panic!("expected DeleteBookmark");
    };
    assert_eq!(name, BookmarkRef::Number(1));
    let AgentAction::Use { member, .. } = parse_single_action(
        r#"{"actions": [{"type": "use", "target": "scroll_of_party_summon", "member": "bob"}]}"#,
    ) else {
        panic!("expected Use");
    };
    assert_eq!(member.as_deref(), Some("bob"));
    let save = parse_single_action(r#"{"actions": [{"type": "bookmark", "name": "mine"}]}"#);
    assert!(matches!(
        action_to_command(&save, None),
        Some(ClientMessage::SaveBookmark { name }) if name == "mine"
    ));
}

#[test]
fn sell_and_drop_qty_defaults_to_none() {
    let AgentAction::Sell { qty, .. } = parse_single_action(
        r#"{"actions": [{"type": "sell", "item": "torch", "merchant": "Rica"}]}"#,
    ) else {
        panic!("expected Sell");
    };
    assert!(qty.is_none());

    let AgentAction::Drop { qty, .. } =
        parse_single_action(r#"{"actions": [{"type": "drop", "item": "torch"}]}"#)
    else {
        panic!("expected Drop");
    };
    assert!(qty.is_none());
}

#[test]
fn sell_and_drop_parse_a_numeric_qty() {
    let AgentAction::Sell { qty, .. } = parse_single_action(
        r#"{"actions": [{"type": "sell", "item": "torch", "merchant": "Rica", "qty": 5}]}"#,
    ) else {
        panic!("expected Sell");
    };
    assert_eq!(qty.unwrap().resolve(100), Some(5));

    let AgentAction::Drop { qty, .. } =
        parse_single_action(r#"{"actions": [{"type": "drop", "item": "torch", "amount": 3}]}"#)
    else {
        panic!("expected Drop");
    };
    assert_eq!(qty.unwrap().resolve(100), Some(3));
}

#[test]
fn sell_qty_accepts_the_word_all() {
    let AgentAction::Sell { qty, .. } = parse_single_action(
        r#"{"actions": [{"type": "sell", "item": "torch", "merchant": "Rica", "qty": "all"}]}"#,
    ) else {
        panic!("expected Sell");
    };
    assert_eq!(qty.unwrap().resolve(7), Some(7));
}

#[test]
fn qty_resolve_rejects_zero_and_unknown_words() {
    assert_eq!(Qty::Count(0).resolve(10), None);
    assert_eq!(Qty::Named("some".to_string()).resolve(10), None);
    // Case-insensitive, tolerates surrounding whitespace.
    assert_eq!(Qty::Named(" ALL ".to_string()).resolve(4), Some(4));
}

#[test]
fn pickup_parses_instance_id_as_number() {
    for json in [
        r#"{"actions": [{"type": "pickup", "item": 6043}]}"#,
        r#"{"actions": [{"type": "loot", "instance_id": 6043}]}"#,
        r#"{"actions": [{"type": "pick_up", "id": 6043}]}"#,
    ] {
        let AgentAction::Pickup { item, .. } = parse_single_action(json) else {
            panic!("expected Pickup for {json}");
        };
        assert!(matches!(item, PickupRef::Id(6043)), "for {json}");
    }
}

#[test]
fn open_chest_parses_its_aliases_and_target() {
    for (json, want) in [
        (r#"{"actions": [{"type": "open_chest"}]}"#, None),
        (r#"{"actions": [{"type": "open_dungeon_chest"}]}"#, None),
        (
            r#"{"actions": [{"type": "open_chest", "chest": "great"}]}"#,
            Some("great"),
        ),
        (
            r#"{"actions": [{"type": "open_chest", "which": "the big one"}]}"#,
            Some("the big one"),
        ),
    ] {
        let AgentAction::OpenChest { chest, .. } = parse_single_action(json) else {
            panic!("expected OpenChest for {json}");
        };
        assert_eq!(chest.as_deref(), want, "for {json}");
    }
}

#[test]
fn sell_parses_its_aliases_for_item_and_merchant() {
    for json in [
        r#"{"actions": [{"type": "sell", "item": "goblin_sword", "merchant": "Rica"}]}"#,
        r#"{"actions": [{"type": "sell_item", "item_id": "goblin_sword", "npc": "Rica"}]}"#,
        r#"{"actions": [{"type": "sell", "name": "goblin_sword", "to": "Rica"}]}"#,
    ] {
        let AgentAction::Sell { item, merchant, .. } = parse_single_action(json) else {
            panic!("expected Sell for {json}");
        };
        assert_eq!(
            (item.as_str(), merchant.as_deref()),
            ("goblin_sword", Some("Rica"))
        );
    }
}

#[test]
fn buy_parses_its_aliases_for_item_and_merchant() {
    for json in [
        r#"{"actions": [{"type": "buy", "item": "healing_potion", "merchant": "Rica"}]}"#,
        r#"{"actions": [{"type": "purchase", "item_def_id": "healing_potion", "from": "Rica"}]}"#,
        r#"{"actions": [{"type": "buy_item", "name": "healing_potion", "target": "Rica"}]}"#,
    ] {
        let AgentAction::Buy { item, merchant, .. } = parse_single_action(json) else {
            panic!("expected Buy for {json}");
        };
        assert_eq!(
            (item.as_str(), merchant.as_deref()),
            ("healing_potion", Some("Rica"))
        );
    }
}

#[test]
fn buyback_parses_its_aliases_and_stays_distinct_from_buy() {
    for json in [
        r#"{"actions": [{"type": "buyback", "item": "iron_sword", "merchant": "Rica"}]}"#,
        r#"{"actions": [{"type": "buy_back", "item_id": "iron_sword", "npc": "Rica"}]}"#,
        r#"{"actions": [{"type": "repurchase", "name": "iron_sword", "from": "Rica"}]}"#,
    ] {
        let AgentAction::Buyback { item, merchant, .. } = parse_single_action(json) else {
            panic!("expected Buyback for {json}");
        };
        assert_eq!(
            (item.as_str(), merchant.as_deref()),
            ("iron_sword", Some("Rica"))
        );
    }
}

#[test]
fn trade_actions_parse_without_a_merchant() {
    let AgentAction::Sell { item, merchant, .. } =
        parse_single_action(r#"{"actions": [{"type": "sell", "item": "worn_iron_sword"}]}"#)
    else {
        panic!("expected Sell");
    };
    assert_eq!(item.as_str(), "worn_iron_sword");
    assert_eq!(merchant, None);

    let AgentAction::Buy { merchant, .. } =
        parse_single_action(r#"{"actions": [{"type": "buy", "item": "healing_potion"}]}"#)
    else {
        panic!("expected Buy");
    };
    assert_eq!(merchant, None);
}

#[test]
fn drop_parses_its_aliases() {
    for json in [
        r#"{"actions": [{"type": "drop", "item": "torch"}]}"#,
        r#"{"actions": [{"type": "drop_item", "item_def_id": "torch"}]}"#,
        r#"{"actions": [{"type": "discard", "name": "torch"}]}"#,
        r#"{"actions": [{"type": "drop", "target": "torch"}]}"#,
    ] {
        let AgentAction::Drop { item, .. } = parse_single_action(json) else {
            panic!("expected Drop for {json}");
        };
        assert_eq!(item, "torch");
    }
}

#[test]
fn break_prop_parses_its_aliases_and_id() {
    for json in [
        r#"{"actions": [{"type": "break_prop", "prop_id": 3}]}"#,
        r#"{"actions": [{"type": "smash", "id": 3}]}"#,
        r#"{"actions": [{"type": "break", "target": 3}]}"#,
    ] {
        let AgentAction::BreakProp { prop_id, .. } = parse_single_action(json) else {
            panic!("expected BreakProp for {json}");
        };
        assert_eq!(prop_id, 3, "for {json}");
    }
}

/// Ids the docs teach as numbers come back as floats after arithmetic,
/// or quoted — the same tolerance move targets already had.
#[test]
fn pickup_and_break_prop_tolerate_float_and_quoted_ids() {
    let AgentAction::Pickup { item, .. } =
        parse_single_action(r#"{"actions": [{"type": "pickup", "target": 6043.0}]}"#)
    else {
        panic!("expected Pickup");
    };
    assert!(matches!(item, PickupRef::Id(6043)));

    for json in [
        r#"{"actions": [{"type": "break_prop", "target": 3.0}]}"#,
        r#"{"actions": [{"type": "break_prop", "target": "3"}]}"#,
    ] {
        let AgentAction::BreakProp { prop_id, .. } = parse_single_action(json) else {
            panic!("expected BreakProp for {json}");
        };
        assert_eq!(prop_id, 3, "for {json}");
    }
}

/// A sell/buy that names only one thing means the goods: its "target"
/// binds to the item, not to the merchant field the alias would pick.
#[test]
fn a_lone_trade_target_names_the_goods() {
    let AgentAction::Sell { item, merchant, .. } =
        parse_single_action(r#"{"actions": [{"type": "sell", "target": "healing_potion"}]}"#)
    else {
        panic!("expected Sell");
    };
    assert_eq!((item.as_str(), merchant), ("healing_potion", None));

    let AgentAction::Buy { item, merchant, .. } =
        parse_single_action(r#"{"actions": [{"type": "buy", "target": "healing_potion"}]}"#)
    else {
        panic!("expected Buy");
    };
    assert_eq!((item.as_str(), merchant), ("healing_potion", None));

    // With the goods named, "target" keeps meaning the merchant.
    let AgentAction::Sell { item, merchant, .. } = parse_single_action(
        r#"{"actions": [{"type": "sell", "item": "healing_potion", "target": "Rica"}]}"#,
    ) else {
        panic!("expected Sell");
    };
    assert_eq!(
        (item.as_str(), merchant.as_deref()),
        ("healing_potion", Some("Rica"))
    );
}

/// The parse error the [BadResponse] event carries must not quote the
/// reply: a model fed its own malformed output continues in that shape.
#[test]
fn a_parse_error_never_echoes_the_reply() {
    let reply = "Sure! I will move to Karl now and greet him warmly.";
    let Err(err) = parse_turn_tolerant(reply) else {
        panic!("expected a parse error");
    };
    let err = err.to_string();
    assert!(!err.contains("Karl"), "{err}");
    assert!(!err.contains("Sure"), "{err}");
}

/// The wording the prompts teach picks the great chest; anything else
/// (including no target at all) leaves the nearest one winning.
#[test]
fn great_chest_selector_covers_what_the_prompts_teach() {
    for want in ["great", "the great chest", "Treasure", "big one", "large"] {
        assert!(asks_for_great_chest(Some(want)), "{want} should select it");
    }
    for other in ["small", "nearest", "clutter", ""] {
        assert!(!asks_for_great_chest(Some(other)), "{other} should not");
    }
    assert!(!asks_for_great_chest(None));
}

#[test]
fn pickup_parses_item_name() {
    for json in [
        r#"{"actions": [{"type": "pickup", "item": "small_sword"}]}"#,
        r#"{"actions": [{"type": "take", "name": "small_sword"}]}"#,
    ] {
        let AgentAction::Pickup { item, .. } = parse_single_action(json) else {
            panic!("expected Pickup for {json}");
        };
        let PickupRef::Name(name) = item else {
            panic!("expected a name ref for {json}");
        };
        assert_eq!(name, "small_sword");
    }
}

/// `use` needs the bag and worn gear, so it resolves in `execute`.
#[test]
fn use_produces_no_direct_command() {
    let action = parse_single_action(r#"{"actions": [{"type": "use", "item": "torch"}]}"#);
    assert!(action_to_command(&action, None).is_none());
}

#[test]
fn reroll_is_read_from_the_action_envelope() {
    assert!(wants_reroll(
        r#"{"thought": "too frail", "actions": [{"type": "reroll"}]}"#
    ));
    assert!(wants_reroll(
        "```json\n{\"actions\": [{\"type\": \"roll_again\"}]}\n```"
    ));
    assert!(!wants_reroll(
        r#"{"thought": "good enough", "actions": [{"type": "wait"}]}"#
    ));
}

#[test]
fn reroll_falls_back_to_the_last_word_said() {
    assert!(wants_reroll("Too weak for a knight. Reroll."));
    assert!(!wants_reroll("I could reroll, but I accept this one."));
}

/// A reply we cannot read must not keep the roll loop spinning.
#[test]
fn unreadable_reply_accepts_the_roll() {
    assert!(!wants_reroll(""));
    assert!(!wants_reroll("Hmm, hard to say."));
    assert!(!wants_reroll(r#"{"actions": []}"#));
}

#[test]
fn party_kick_and_promote_parse_their_member() {
    let AgentAction::PartyKick { player } =
        parse_single_action(r#"{"actions": [{"type": "party_kick", "target": "darkcocoa"}]}"#)
    else {
        panic!("expected PartyKick");
    };
    assert_eq!(player, "darkcocoa");

    let AgentAction::PartyPromote { player } =
        parse_single_action(r#"{"actions": [{"type": "promote", "player": "darkcocoa"}]}"#)
    else {
        panic!("expected PartyPromote via alias");
    };
    assert_eq!(player, "darkcocoa");
}

#[test]
fn friend_actions_parse_with_aliases() {
    let AgentAction::FriendAccept { player } =
        parse_single_action(r#"{"actions": [{"type": "friend_accept"}]}"#)
    else {
        panic!("expected FriendAccept");
    };
    assert_eq!(player, None);

    let AgentAction::FriendDecline { player } =
        parse_single_action(r#"{"actions": [{"type": "decline_friend", "target": "Mallory"}]}"#)
    else {
        panic!("expected FriendDecline via alias");
    };
    assert_eq!(player.as_deref(), Some("Mallory"));

    let AgentAction::FriendRemove { player } =
        parse_single_action(r#"{"actions": [{"type": "unfriend", "target": "Mallory"}]}"#)
    else {
        panic!("expected FriendRemove via alias");
    };
    assert_eq!(player, "Mallory");

    assert!(matches!(
        parse_single_action(r#"{"actions": [{"type": "friends_online"}]}"#),
        AgentAction::FriendsOnline
    ));
}

#[test]
fn friends_online_sends_the_request_over_the_socket() {
    let action = parse_single_action(r#"{"actions": [{"type": "friends_online"}]}"#);
    assert!(matches!(
        action_to_command(&action, None),
        Some(ClientMessage::RequestFriendsOnline)
    ));
}

#[test]
fn tip_hat_parses_bare_and_with_a_float_or_string_id() {
    let AgentAction::TipHat { hat, amount } =
        parse_single_action(r#"{"actions": [{"type": "tip_hat", "amount": 20}]}"#)
    else {
        panic!("expected TipHat");
    };
    assert_eq!(hat, None);
    assert_eq!(amount, 20);

    // Ids print as numbers, so LLMs send floats and quoted numbers.
    for json in [
        r#"{"actions": [{"type": "tip_hat", "target": 7.0, "amount": 20}]}"#,
        r#"{"actions": [{"type": "tip", "hat_id": "7", "copper": 20}]}"#,
    ] {
        let AgentAction::TipHat { hat, amount } = parse_single_action(json) else {
            panic!("expected TipHat for {json}");
        };
        assert_eq!(hat, Some(7), "for {json}");
        assert_eq!(amount, 20, "for {json}");
    }
}

#[test]
fn decline_trade_parses_and_stays_off_the_socket() {
    let action = parse_single_action(r#"{"actions": [{"type": "decline_trade"}]}"#);
    assert!(matches!(action, AgentAction::DeclineTrade));
    assert!(action_to_command(&action, None).is_none());
    assert!(!action.takes_over_movement());
}

#[test]
fn stop_fishing_parses() {
    let action = parse_single_action(r#"{"actions": [{"type": "stop_fishing"}]}"#);
    assert!(matches!(
        action_to_command(&action, None),
        Some(ClientMessage::FishingStop)
    ));
}

// ---- Guardrail: every JSON action hint embedded in prompt text must
// parse under the real action schema, so drift (like the party_accept
// hint once saying "action" instead of "type") breaks here instead of
// silently confusing the model.

/// Undo Rust string-literal escaping so hints in .rs sources read as
/// they will render: join `\`-newline continuations, then `{{`→`{`,
/// `}}`→`}`, `\"`→`"`.
fn unescape_rust_literals(src: &str) -> String {
    let mut joined = String::with_capacity(src.len());
    for (i, chunk) in src.split("\\\n").enumerate() {
        joined.push_str(if i == 0 { chunk } else { chunk.trim_start() });
    }
    joined
        .replace("{{", "{")
        .replace("}}", "}")
        .replace("\\\"", "\"")
}

/// Fill the value placeholders hints use (`"item": ...`, `"prop_id": N`).
fn fill_placeholders(text: &str) -> String {
    text.replace(": ...,", r#": "x","#)
        .replace(": ...}", r#": "x"}"#)
        .replace(": N,", ": 1,")
        .replace(": N}", ": 1}")
}

/// Action hints in `text`: balanced JSON objects starting at `{"` that
/// carry a "type" key. Objects without one (the favor examples)
/// document response fields, not actions.
fn extract_hints(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < bytes.len() {
        if bytes[i] == b'{' && bytes.get(i + 1) == Some(&b'"') {
            let mut stream =
                serde_json::Deserializer::from_str(&text[i..]).into_iter::<serde_json::Value>();
            if let Some(Ok(_)) = stream.next() {
                let len = stream.byte_offset();
                let hint = &text[i..i + len];
                if hint.contains("\"type\"") {
                    out.push(hint);
                }
                i += len;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Every `.txt` under `dir`, recursively, except LLM-written memory files.
fn prompt_files_under(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            prompt_files_under(&path, out);
        } else if path.extension() == Some("txt".as_ref())
            && path.file_name() != Some("memory.txt".as_ref())
        {
            out.push(path);
        }
    }
}

#[test]
fn embedded_prompt_hints_match_the_action_schema() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files: Vec<_> = ["src/driver/prompt.rs", "data/system_prompt.txt"]
        .iter()
        .map(|f| root.join(f))
        .collect();
    for entry in std::fs::read_dir(root.join("src/state")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension() == Some("rs".as_ref()) {
            files.push(path);
        }
    }
    for dir in ["data/templates", "data/user_prompts", "data/npcs"] {
        prompt_files_under(&root.join(dir), &mut files);
    }
    // Floors catch extractor rot (a hint drifting into unparseable JSON
    // silently drops out of extraction); unlisted files default to 0.
    let floors = [
        ("src/driver/prompt.rs", 2),
        ("src/state/dungeon.rs", 1),
        ("src/state/world_state.rs", 1),
        ("data/system_prompt.txt", 26),
        ("guard.txt", 2),
        ("merchant.txt", 1),
        ("newcomer.txt", 1),
        ("veteran.txt", 1),
    ];
    for path in files {
        let name = path.strip_prefix(root).unwrap().display().to_string();
        let raw = std::fs::read_to_string(&path)
            .unwrap()
            // Check what the model reads: the {{ACTIONS}} slot filled,
            // exactly as load_system_prompt fills it.
            .replace(
                "{{ACTIONS}}",
                &action_reference(&Roles {
                    trader: true,
                    officiant: true,
                    inn_staff: true,
                    bard: true,
                    guard_captain: true,
                    maid_manager: true,
                    adventurer: true,
                }),
            );
        let text = if name.ends_with(".rs") {
            unescape_rust_literals(&raw)
        } else {
            raw
        };
        let text = fill_placeholders(&text);
        let hints = extract_hints(&text);
        let floor = floors
            .iter()
            .find(|(f, _)| name.ends_with(f))
            .map_or(0, |&(_, n)| n);
        assert!(
            hints.len() >= floor,
            "{name}: expected at least {floor} action hints, extractor found {}",
            hints.len()
        );
        for hint in hints {
            let wrapped = format!(r#"{{"actions": [{hint}]}}"#);
            let turn = parse_turn_tolerant(&wrapped)
                .unwrap_or_else(|e| panic!("{name}: hint is not JSON: {hint}\n{e}"));
            assert!(
                turn.errors.is_empty(),
                "{name}: embedded action hint does not parse: {hint}\n{:?}",
                turn.errors
            );
        }
    }
}

// ACTION_SPECS is the single source of the action documentation; these
// tests weld it to the enum so neither can drift from the other.

/// Every action the parser accepts is documented, and nothing that no
/// longer exists stays documented. The parser side comes from serde's own
/// unknown-variant error, which lists the enum's variant names — so this
/// needs no hand-maintained second list.
#[test]
fn action_docs_cover_exactly_the_parser_actions() {
    let msg = serde_json::from_value::<AgentAction>(serde_json::json!({"type": "__nope__"}))
        .unwrap_err()
        .to_string();
    let listed = msg
        .split("expected one of ")
        .nth(1)
        .expect("serde unknown-variant error should list the variants");
    let parser: std::collections::BTreeSet<&str> = listed
        .split('`')
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .collect();
    let documented: std::collections::BTreeSet<&str> = ACTION_SPECS
        .iter()
        .flat_map(|s| s.names.iter().chain(s.aliases).copied())
        .collect();
    assert_eq!(
        parser, documented,
        "ACTION_SPECS drifted from the AgentAction enum"
    );
}

#[test]
fn role_actions_are_documented_only_for_their_role() {
    let shown = |roles: Roles, action: &str| {
        action_reference(&roles).contains(&format!(r#""type": "{action}""#))
    };
    let player = Roles::default();
    let trader = Roles {
        trader: true,
        ..player
    };
    let officiant = Roles {
        officiant: true,
        ..player
    };
    let inn_staff = Roles {
        inn_staff: true,
        ..player
    };
    let bard = Roles {
        bard: true,
        ..player
    };
    assert!(shown(player, "move"));
    assert!(!shown(player, "open_trade") && !shown(player, "offer_pledge"));
    assert!(shown(trader, "open_trade") && shown(trader, "offer_deal"));
    assert!(!shown(trader, "offer_pledge"));
    assert!(shown(officiant, "offer_pledge") && !shown(officiant, "open_trade"));
    assert!(shown(inn_staff, "serve") && !shown(player, "serve"));
    assert!(!shown(inn_staff, "open_trade"));
    assert!(shown(bard, "recite") && !shown(player, "recite"));

    let added = role_action_reference(&officiant);
    assert!(added.contains("offer_pledge") && !added.contains(r#""type": "move""#));
    assert!(role_action_reference(&player).is_empty());
}

/// Every example line in the docs parses with the real parser and sits
/// under the block that documents its action type.
#[test]
fn every_documented_example_parses() {
    for spec in ACTION_SPECS {
        let examples: Vec<&str> = spec
            .doc
            .lines()
            .map(str::trim)
            .filter(|l| l.starts_with(r#"{"type""#) || l.starts_with(r#"{"name":"info""#))
            .collect();
        assert!(
            !examples.is_empty(),
            "doc block {:?} shows no example",
            spec.names
        );
        for line in examples {
            let value: serde_json::Value = serde_json::from_str(line)
                .unwrap_or_else(|e| panic!("doc example is not JSON: {line}\n{e}"));
            let tag = value["type"]
                .as_str()
                .or_else(|| value["name"].as_str())
                .unwrap();
            assert!(
                spec.names.contains(&tag),
                "example sits under the wrong doc block: {line}"
            );
            // The whole turn parser, not bare serde: normalising numeric
            // ids is part of reading a turn.
            let turn = parse_turn_tolerant(&format!(r#"{{"actions": [{line}]}}"#)).unwrap();
            assert!(
                turn.errors.is_empty(),
                "doc example no longer parses: {line}\n{:?}",
                turn.errors
            );
        }
    }
}

/// The shared prompt keeps its `{{ACTIONS}}` slot — without it the
/// generated reference silently stops reaching the model.
#[test]
fn system_prompt_file_carries_the_actions_slot() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/data/system_prompt.txt");
    let text = std::fs::read_to_string(path).unwrap();
    assert!(
        text.contains("{{ACTIONS}}"),
        "data/system_prompt.txt lost its {{{{ACTIONS}}}} slot"
    );
}

/// Ground item ids print as numbers, so LLMs write them as numbers. They
/// reach the resolver as the string it reads shapes off.
#[test]
fn a_numeric_move_target_survives_as_a_string() {
    // A model that did arithmetic writes 6043.0, and a number left where a
    // string belongs loses the whole response, not just this action.
    for json in [
        r#"{"actions": [{"type": "move", "target": 6043}]}"#,
        r#"{"actions": [{"type": "move", "target": 6043.0}]}"#,
    ] {
        let AgentAction::Move { target, x, z, .. } = parse_single_action(json) else {
            panic!("expected Move for {json}");
        };
        assert_eq!(target.as_deref(), Some("6043"));
        assert_eq!((x, z), (None, None));
    }
}

/// 16-point compass, screen-relative, and heading-relative words resolve.
#[test]
fn the_compass_words_resolve() {
    let close = |got: Option<(f32, f32)>, (ex, ez): (f32, f32)| {
        let (gx, gz) = got.expect("expected direction");
        assert!(
            (gx - ex).abs() < 1e-3 && (gz - ez).abs() < 1e-3,
            "got ({gx}, {gz}), expected ({ex}, {ez})"
        );
    };
    close(direction_to_offset("north", None), (0.0, -1.0));
    close(direction_to_offset(" EAST ", None), (1.0, 0.0));
    close(
        direction_to_offset("sw", None),
        (
            -std::f32::consts::FRAC_1_SQRT_2,
            std::f32::consts::FRAC_1_SQRT_2,
        ),
    );
    close(
        direction_to_offset("north-northwest", None),
        (
            (-22.5f32).to_radians().sin(),
            -(-22.5f32).to_radians().cos(),
        ),
    );

    // Default isometric camera (-45°): up=NE, right=SE, down=SW, left=NW.
    let iso = Some(MoveBasis {
        heading: std::f32::consts::FRAC_PI_2, // facing East (+X)
        camera_yaw: crate::state::DEFAULT_CAMERA_YAW,
    });
    let s = std::f32::consts::FRAC_1_SQRT_2;
    close(direction_to_offset("up", iso), (s, -s));
    close(direction_to_offset("right", iso), (s, s));
    close(direction_to_offset("down", iso), (-s, s));
    close(direction_to_offset("left", iso), (-s, -s));
    // 2 o'clock (60° on screen) equals 45° world under isometric pitch → East.
    close(direction_to_offset("2 o'clock", iso), (1.0, 0.0));
    close(direction_to_offset("2oclock", iso), (1.0, 0.0));
    close(direction_to_offset("10oclock", iso), (0.0, -1.0));
    close(direction_to_offset("12oclock", iso), (s, -s));
    close(direction_to_offset("3oclock", iso), (s, s));
    // Isometric pitch projection of up-right lands at exact 45° on screen.
    let (urx, urz) = direction_to_offset("up-right", iso).unwrap();
    let up_comp = urx * s - urz * s;
    let right_comp = urx * s + urz * s;
    let screen_y = up_comp / 3.0_f32.sqrt();
    assert!((screen_y - right_comp).abs() < 1e-4);
    close(direction_to_offset("forward", iso), (1.0, 0.0));
    close(direction_to_offset("back", iso), (-1.0, 0.0));

    // North-up camera (0°): up=N, right=E.
    let north_up = Some(MoveBasis {
        heading: 0.0, // facing South (+Z)
        camera_yaw: 0.0,
    });
    close(direction_to_offset("up", north_up), (0.0, -1.0));
    close(direction_to_offset("right", north_up), (1.0, 0.0));
    close(direction_to_offset("forward", north_up), (0.0, 1.0));
    close(direction_to_offset("back", north_up), (0.0, -1.0));
}

/// Anything else stops the move. Guessing north walked the agent the
/// wrong way with nothing in the transcript to explain it.
#[test]
fn a_word_that_is_not_a_direction_is_not_guessed_at() {
    let basis = Some(MoveBasis {
        heading: 0.0,
        camera_yaw: crate::state::DEFAULT_CAMERA_YAW,
    });
    for junk in ["sideways", "왼쪽", "over there", ""] {
        assert_eq!(direction_to_offset(junk, basis), None, "{junk}");
    }
    assert_eq!(direction_to_offset("forward", None), None);
    assert_eq!(direction_to_offset("left", None), None);

    let pos = onlinerpg_shared::Position {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };
    assert_eq!(
        resolve_move_goal(
            &None,
            &None,
            &Some("sideways".to_string()),
            &Some(10.0),
            Some(&pos),
            basis,
        ),
        Err(GoalError::BadDirection("sideways".to_string()))
    );
}

/// Only speech and waiting report themselves; everything else owes the
/// LLM an outcome. A miscategorised action silently loses its feedback.
#[test]
fn only_speech_and_waiting_report_themselves() {
    for quiet in [
        AgentAction::Say {
            message: "hi".to_string(),
        },
        AgentAction::PartySay {
            message: "hi".to_string(),
        },
        AgentAction::FamilySay {
            message: "hi".to_string(),
        },
        AgentAction::Wait,
    ] {
        assert!(quiet.outcome_speaks_for_itself(), "{quiet:?}");
    }
    for owes in [
        AgentAction::Move {
            target: None,
            x: Some(1.0),
            y: None,
            z: Some(2.0),
            direction: None,
            distance: None,
            depth: None,
            floor: None,
            sprint: None,
            stop_on_attack: false,
            stop_on_aggro: false,
            then_attack_nearest: false,
            potion_hp_percent: None,
            potion: None,
        },
        AgentAction::Attack {
            monster_id: "m21".to_string(),
            sprint: None,
            skill: None,
            on_skill: std::collections::HashMap::new(),
            retreat_hp_percent: None,
            potion_hp_percent: None,
            potion: None,
            hits: None,
        },
        AgentAction::Use {
            item: "torch".to_string(),
            bookmark: None,
            member: None,
        },
        AgentAction::PartyLeave,
    ] {
        assert!(!owes.outcome_speaks_for_itself(), "{owes:?}");
    }
}

#[test]
fn attack_hits_parses_aliases_and_rejects_zero() {
    let parsed = parse_attack_action(&serde_json::json!({
        "type": "attack",
        "target": "m21",
        "hits": 1
    }))
    .unwrap()
    .unwrap();
    assert_eq!(parsed.target, "m21");
    assert_eq!(parsed.hits.map(std::num::NonZeroU32::get), Some(1));

    for alias in ["max_hits", "swings", "shots"] {
        let parsed = parse_attack_action(&serde_json::json!({
            "type": "attack",
            "target": "m21",
            alias: 2
        }))
        .unwrap()
        .unwrap();
        assert_eq!(
            parsed.hits.map(std::num::NonZeroU32::get),
            Some(2),
            "alias {alias}"
        );
    }

    assert!(
        parse_attack_action(&serde_json::json!({
            "type": "attack",
            "target": "m21",
            "hits": 0
        }))
        .is_err(),
        "hits=0 must be rejected"
    );
}

#[test]
fn move_auto_potion_parses_aliases_and_forwards_for_then_attack_nearest() {
    for (pct_key, item_key) in [
        ("potion_hp_percent", "potion"),
        ("heal_hp_percent", "potion_item"),
        ("auto_potion_hp_percent", "potion"),
    ] {
        let json = serde_json::json!({
            "type": "move",
            "depth": 25,
            "then_attack_nearest": true,
            pct_key: 65,
            item_key: "greater_healing_potion"
        });
        let AgentAction::Move {
            potion_hp_percent,
            potion,
            ..
        } = parse_single_action(&serde_json::json!({ "actions": [&json] }).to_string())
        else {
            panic!("expected Move");
        };
        assert_eq!(potion_hp_percent, Some(65), "{pct_key}");
        assert_eq!(
            potion.as_deref(),
            Some("greater_healing_potion"),
            "{item_key}"
        );

        let forwarded = parse_move_then_attack(&json).unwrap().auto_potion.unwrap();
        assert_eq!(forwarded.hp_percent, 65);
        assert_eq!(forwarded.item.as_deref(), Some("greater_healing_potion"));
    }

    assert!(parse_move_then_attack(&serde_json::json!({
        "type": "move",
        "depth": 25,
        "potion_hp_percent": 65
    }))
    .is_none());
}

#[test]
fn move_parses_stop_on_aggro() {
    let AgentAction::Move { stop_on_aggro, .. } =
        parse_single_action(r#"{"actions": [{"type": "move", "x": 1.0, "z": 2.0}]}"#)
    else {
        panic!("expected Move");
    };
    assert!(!stop_on_aggro);

    let AgentAction::Move { stop_on_aggro, .. } = parse_single_action(
        r#"{"actions": [{"type": "move", "x": 1.0, "z": 2.0, "stop_on_aggro": true}]}"#,
    ) else {
        panic!("expected Move");
    };
    assert!(stop_on_aggro);
}

#[test]
fn land_account_actions_parse_with_aliases_and_string_amounts() {
    for json in [
        r#"{"actions": [{"type": "land_account"}]}"#,
        r#"{"actions": [{"type": "estate_tax"}]}"#,
        r#"{"actions": [{"type": "tax_account"}]}"#,
    ] {
        assert!(
            matches!(parse_single_action(json), AgentAction::LandAccount),
            "{json}"
        );
    }

    for json in [
        r#"{"actions": [{"type": "land_deposit", "amount": 20000}]}"#,
        r#"{"actions": [{"type": "tax_deposit", "copper": "20000"}]}"#,
        r#"{"actions": [{"type": "pay_tax", "gold": 20000}]}"#,
    ] {
        assert!(
            matches!(
                parse_single_action(json),
                AgentAction::LandDeposit { amount: 20_000 }
            ),
            "{json}"
        );
    }

    for json in [
        r#"{"actions": [{"type": "land_withdraw", "amount": 5000}]}"#,
        r#"{"actions": [{"type": "tax_withdraw", "copper": "5000"}]}"#,
    ] {
        assert!(
            matches!(
                parse_single_action(json),
                AgentAction::LandWithdraw { amount: 5_000 }
            ),
            "{json}"
        );
    }
}

#[test]
fn salon_actions_parse_menu_and_change_appearance_aliases() {
    for json in [
        r#"{"actions": [{"type": "salon"}]}"#,
        r#"{"actions": [{"type": "salon_menu"}]}"#,
    ] {
        assert!(
            matches!(
                parse_single_action(json),
                AgentAction::Salon {
                    face: None,
                    hair: None,
                    hair_color: None,
                    eye_color: None
                }
            ),
            "{json}"
        );
    }

    for json in [
        r#"{"actions": [{"type": "change_appearance", "face": "rugged", "hair": "wavy_bone", "hair_color": "blond", "eye_color": "blue"}]}"#,
        r#"{"actions": [{"type": "restyle", "face_style": "rugged", "hair_style": "wavy_bone", "hair_color": "blond", "eye_color": "blue"}]}"#,
        r#"{"actions": [{"type": "salon", "face": "rugged", "hairstyle": "wavy_bone", "hair_color": "blond", "eye_color": "blue"}]}"#,
    ] {
        let AgentAction::Salon {
            face,
            hair,
            hair_color,
            eye_color,
        } = parse_single_action(json)
        else {
            panic!("expected Salon for {json}");
        };
        assert_eq!(face.as_deref(), Some("rugged"));
        assert_eq!(hair.as_deref(), Some("wavy_bone"));
        assert_eq!(hair_color.as_deref(), Some("blond"));
        assert_eq!(eye_color.as_deref(), Some("blue"));
    }
}

#[test]
fn inspect_parses_aliases_and_use_ability_auscultation() {
    for json in [
        r#"{"actions": [{"type": "inspect", "target": "Alice"}]}"#,
        r#"{"actions": [{"type": "auscultation", "player": "Alice"}]}"#,
        r#"{"actions": [{"type": "auscultate", "monster_id": "Alice"}]}"#,
    ] {
        let AgentAction::Inspect { target, .. } = parse_single_action(json) else {
            panic!("expected Inspect for {json}");
        };
        assert_eq!(target, "Alice");
    }

    for json in [
        r#"{"actions": [{"type": "use_ability", "ability": "auscultation", "target": "m14"}]}"#,
        r#"{"actions": [{"type": "use_ability", "ability": "inspect", "target": "m14"}]}"#,
    ] {
        let AgentAction::UseAbility {
            ability: AgentAbility::Auscultation,
            monster_id,
        } = parse_single_action(json)
        else {
            panic!("expected Auscultation ability for {json}");
        };
        assert_eq!(monster_id.as_deref(), Some("m14"));
    }
}

#[test]
fn the_sit_doc_lists_every_inn_special_with_its_effect() {
    let doc = ACTION_SPECS
        .iter()
        .find(|spec| spec.names.contains(&"sit"))
        .unwrap()
        .doc
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let menu = crate::item_defs::specials_menu();
    let specials: Vec<&str> = menu.split(", ").collect();
    assert_eq!(specials.len(), 7, "{menu}");
    for special in specials {
        assert!(special.ends_with(')'), "{special} has no effect listed");
        assert!(doc.contains(special), "sit doc lacks {special}");
    }
}

#[test]
fn pawnshop_actions_parse_with_defaults() {
    use onlinerpg_shared::pawnshop::PawnSort;

    let turn = parse_turn_tolerant(
        r#"{"actions": [{"type": "pawnshop"},
            {"type": "browse_pawnshop", "item": "sword", "sort": "price_asc", "page": 2},
            {"type": "list_pawn_item", "instance_id": 12, "quantity": 1, "price": 15000}]}"#,
    )
    .unwrap();
    assert!(matches!(
        turn.actions[0],
        AgentAction::Pawnshop {
            item: None,
            sort: PawnSort::Newest,
            page: None
        }
    ));
    assert!(matches!(
        &turn.actions[1],
        AgentAction::Pawnshop { item: Some(item), sort: PawnSort::PriceAsc, page: Some(2) }
            if item == "sword"
    ));
    assert!(matches!(
        turn.actions[2],
        AgentAction::ListPawnItem {
            instance_id: 12,
            quantity: 1,
            price: 15_000
        }
    ));
}
