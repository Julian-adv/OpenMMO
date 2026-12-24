use super::*;

/// A stack survives a sale one unit at a time, so the units left in it
/// have to stay sellable for the rest of the turn. A drop takes the lot.
#[test]
fn selling_off_a_stack_leaves_the_rest_of_it_reachable() {
    let (mut s, _rx) = test_state();
    s.self_bag = vec![bag_item(7, "healing_potion", 3)];

    let mut spent: HashMap<u64, u32> = HashMap::new();
    for unit in 1..=3 {
        let copies = s
            .find_carried_bag_copies("healing_potion", &spent, true)
            .unwrap_or_else(|| panic!("unit {unit} of 3 should still be in the bag"));
        let CarriedBagCopies::InBag { copies, .. } = copies else {
            panic!("expected InBag");
        };
        assert_eq!(copies, vec![(7, 4 - unit)]);
        *spent.entry(7).or_default() += 1;
    }
    assert!(s
        .find_carried_bag_copies("healing_potion", &spent, true)
        .is_none());

    let dropped = HashMap::from([(7, u32::MAX)]);
    assert!(s
        .find_carried_bag_copies("healing_potion", &dropped, true)
        .is_none());
}

/// A stack fragmented across two separate bag entries (e.g. two
/// non-stackable pickups sharing an item_def_id, or a stack that never
/// merged) is gathered as one pool spanning both instances.
#[test]
fn fragmented_stacks_are_gathered_across_every_instance() {
    let (mut s, _rx) = test_state();
    s.self_bag = vec![bag_item(1, "old_boot", 1), bag_item(2, "old_boot", 1)];

    let CarriedBagCopies::InBag { def_id, copies, .. } = s
        .find_carried_bag_copies("old_boot", &HashMap::new(), true)
        .unwrap()
    else {
        panic!("expected InBag");
    };
    assert_eq!(def_id, "old_boot");
    assert_eq!(copies, vec![(1, 1), (2, 1)]);
}

/// Worn-only items report `WornOnly`, not `None` — the caller needs to
/// tell "nothing by that name" apart from "you're wearing it".
#[test]
fn worn_only_item_is_not_a_bag_copy() {
    let (mut s, _rx) = test_state();
    s.self_equipped.insert(
        onlinerpg_shared::inventory::EquipSlot::MainHand,
        bag_item(9, "iron_sword", 1),
    );

    let CarriedBagCopies::WornOnly { def_id } = s
        .find_carried_bag_copies("iron_sword", &HashMap::new(), true)
        .unwrap()
    else {
        panic!("expected WornOnly");
    };
    assert_eq!(def_id, "iron_sword");
}

/// The server refuses a sale or drop that names a locked copy, so locked
/// copies stay out of the pool and are only counted.
#[test]
fn locked_copies_are_left_out_and_counted() {
    let (mut s, _rx) = test_state();
    let mut locked = bag_item(1, "old_boot", 1);
    locked.locked = true;
    s.self_bag = vec![
        locked,
        bag_item(2, "old_boot", 1),
        bag_item(3, "old_boot", 1),
    ];

    let CarriedBagCopies::InBag {
        copies, skipped, ..
    } = s
        .find_carried_bag_copies("old_boot", &HashMap::new(), true)
        .unwrap()
    else {
        panic!("expected InBag");
    };
    assert_eq!(copies, vec![(2, 1), (3, 1)]);
    assert_eq!(skipped.locked, 1);
    assert_eq!(skipped.lent, 0);
}

#[test]
fn deposits_include_owned_locked_items_but_skip_lent_ones() {
    let (mut s, _rx) = test_state();
    let mut locked = bag_item(1, "old_boot", 1);
    locked.locked = true;
    let mut lent = bag_item(3, "old_boot", 1);
    lent.lent = true;
    s.self_bag = vec![lent, locked, bag_item(2, "old_boot", 1)];

    let CarriedBagCopies::InBag {
        copies, skipped, ..
    } = s
        .find_carried_bag_copies("old_boot", &HashMap::new(), false)
        .unwrap()
    else {
        panic!("expected InBag");
    };
    assert_eq!(copies, vec![(1, 1), (2, 1)]);
    assert_eq!(skipped.locked, 0);
    assert_eq!(skipped.lent, 1);
}

#[test]
fn only_locked_copies_report_all_locked() {
    let (mut s, _rx) = test_state();
    let mut stack = bag_item(1, "healing_potion", 4);
    stack.locked = true;
    let mut boot = bag_item(2, "healing_potion", 1);
    boot.locked = true;
    s.self_bag = vec![stack, boot];

    let CarriedBagCopies::InBag {
        def_id,
        copies,
        skipped,
    } = s
        .find_carried_bag_copies("healing_potion", &HashMap::new(), true)
        .unwrap()
    else {
        panic!("expected locked stacks");
    };
    assert_eq!(def_id, "healing_potion");
    assert!(copies.is_empty());
    assert_eq!(skipped.locked, 5);
}

#[test]
fn bag_shows_status_per_copy_in_full_and_compact_views() {
    use onlinerpg_shared::inventory::EquipSlot;
    let (mut s, _rx) = test_state();
    let mut stack = bag_item(2, "apple", 3);
    stack.locked = true;
    let mut lent = bag_item(3, "maid_top", 1);
    lent.lent = true;
    let mut both = bag_item(4, "maid_top", 1);
    both.lent = true;
    both.locked = true;
    s.self_bag = vec![bag_item(1, "apple", 1), stack, lent, both];
    let mut worn = bag_item(5, "maid_top", 1);
    worn.lent = true;
    s.self_equipped.insert(EquipSlot::Chest, worn);
    for full in [true, false] {
        let view = s.take_world_state(full);
        assert!(view.contains("You are wearing: chest: maid_top [lent]"));
        assert!(
            view.lines().any(|line| line
                == "Your bag: apple, apple x3 [locked], maid_top [lent], maid_top [locked] [lent]"),
            "{view}"
        );
    }
}

/// Mirrors the server's `loaded_ammo`: only ammo of the weapon's kind counts,
/// and a spare bow in the bag is not a round.
#[test]
fn a_bow_needs_arrows_of_its_kind_in_the_bag() {
    use onlinerpg_shared::inventory::EquipSlot;
    let (mut s, _rx) = test_state();
    assert_eq!(s.missing_ammo(), None);
    s.self_equipped
        .insert(EquipSlot::MainHand, bag_item(1, "iron_sword", 1));
    assert_eq!(s.missing_ammo(), None);
    s.self_equipped
        .insert(EquipSlot::MainHand, bag_item(1, "bow", 1));
    s.self_bag = vec![bag_item(2, "bow", 1)];
    assert_eq!(s.missing_ammo(), Some("arrow"));
    s.self_bag.push(bag_item(3, "steel_arrow", 5));
    assert_eq!(s.missing_ammo(), None);
}
