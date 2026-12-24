use onlinerpg_shared::door::DoorId;
use onlinerpg_shared::dungeon::{
    cart_track_ref, cell_center, door_position, interior_doors, rail_tracks, FloorLayout,
    LiftState, PropKind, StairShaft,
};
use onlinerpg_shared::interest::{Bounds, Space, SubjectArea};
use onlinerpg_shared::{Position, ServerMessage};

use super::interest::Interest;

fn area(id: &str, depth: u8, bounds: Bounds) -> SubjectArea {
    SubjectArea {
        bounds,
        space: if depth == 0 {
            Space::Surface
        } else {
            Space::Dungeon {
                id: id.to_owned(),
                depth,
            }
        },
    }
}

fn prop_gone(id: &str, depth: u8, prop_id: u32) -> ServerMessage {
    ServerMessage::DungeonPropState {
        entrance_id: id.to_owned(),
        depth,
        prop_id,
        active: false,
        broken: false,
        opened: false,
        offset: 0,
    }
}

fn lift_message(id: &str, depth: u8, state: LiftState, active: bool) -> ServerMessage {
    ServerMessage::DungeonLift {
        entrance_id: id.to_owned(),
        depth,
        state,
        active,
    }
}

/// Each lift with its upper floor.
fn lifts(layouts: &[FloorLayout]) -> impl Iterator<Item = (u8, StairShaft)> + '_ {
    layouts
        .iter()
        .filter_map(|l| Some((l.depth, l.down_shaft.filter(|s| s.lift)?)))
}

impl Interest {
    pub(super) fn publish_lift(&mut self, id: &str, depth: u8, state: LiftState) {
        let message = lift_message(id, depth, state, true);
        self.update_snapshot(&format!("lift:{id}:{depth}"), message.clone(), |snapshot| {
            *snapshot = vec![message]
        });
    }

    pub(super) fn reset_dungeon_props(
        &mut self,
        id: &str,
        layouts: &[FloorLayout],
        kinds: impl Fn(PropKind) -> bool,
    ) {
        for layout in layouts {
            for (index, prop) in layout.props.iter().enumerate() {
                if !kinds(prop.kind) {
                    continue;
                }
                let state = ServerMessage::DungeonPropState {
                    entrance_id: id.to_owned(),
                    depth: layout.depth,
                    prop_id: index as u32,
                    active: true,
                    broken: false,
                    opened: false,
                    offset: 0,
                };
                self.update_snapshot(
                    &format!("prop:{id}:{}:{index}", layout.depth),
                    state.clone(),
                    |snapshot| *snapshot = vec![state],
                );
            }
        }
    }

    /// Drop the interior door and prop subjects of a maze being replaced.
    pub(super) fn remove_dungeon_floors(&mut self, id: &str, layouts: &[FloorLayout]) {
        for (depth, _) in lifts(layouts) {
            self.remove(
                &format!("lift:{id}:{depth}"),
                vec![lift_message(id, depth, LiftState::Upper, false)],
            );
        }
        for layout in layouts {
            let depth = layout.depth;
            for door in interior_doors(layout) {
                let door = DoorId::dungeon(id, depth, door.door_id);
                self.remove(&door.to_string(), vec![door.state(None)]);
            }
            for (index, _) in layout
                .props
                .iter()
                .enumerate()
                .filter(|(_, prop)| prop.kind.is_interactive())
            {
                self.remove(
                    &format!("prop:{id}:{depth}:{index}"),
                    vec![prop_gone(id, depth, index as u32)],
                );
            }
        }
    }

    pub(super) fn seed_dungeon(&mut self, id: &str, entrance: &Position, layouts: &[FloorLayout]) {
        let doors = std::iter::once((0, 0)).chain(layouts.iter().flat_map(|layout| {
            interior_doors(layout)
                .into_iter()
                .map(move |door| (layout.depth, door.door_id))
        }));
        for (depth, door_id) in doors {
            let door = DoorId::dungeon(id, depth, door_id);
            let key = door.to_string();
            if self.has_subject(&key) {
                continue;
            }
            let Some(position) = door_position(entrance, layouts, depth, door_id) else {
                continue;
            };
            let state = door.state(Some(false));
            self.publish(
                key,
                vec![area(id, depth, Bounds::Point(position))],
                vec![state.clone()],
                vec![door.state(None)],
                vec![state],
            );
        }
        for (depth, shaft) in lifts(layouts) {
            let key = format!("lift:{id}:{depth}");
            if self.has_subject(&key) {
                continue;
            }
            let state = lift_message(id, depth, LiftState::Upper, true);
            let cell = shaft.lift_landing_cell();
            self.publish(
                key,
                [depth, depth + 1]
                    .map(|d| area(id, d, Bounds::Point(cell_center(entrance, d, cell))))
                    .to_vec(),
                vec![state.clone()],
                vec![lift_message(id, depth, LiftState::Upper, false)],
                vec![state],
            );
        }
        for layout in layouts {
            let mut tracks = None;
            for (index, prop) in layout
                .props
                .iter()
                .enumerate()
                .filter(|(_, prop)| prop.kind.is_interactive())
            {
                let prop_id = index as u32;
                let depth = layout.depth;
                let key = format!("prop:{id}:{depth}:{prop_id}");
                if self.has_subject(&key) {
                    continue;
                }
                let state = ServerMessage::DungeonPropState {
                    entrance_id: id.to_owned(),
                    depth,
                    prop_id,
                    active: true,
                    broken: false,
                    opened: false,
                    offset: 0,
                };
                // A cart is heard anywhere along the connected track it slides on.
                let areas = match (prop.kind == PropKind::MineRailCart)
                    .then(|| {
                        cart_track_ref(tracks.get_or_insert_with(|| rail_tracks(layout)), prop)
                    })
                    .flatten()
                {
                    Some(pos) => pos
                        .track
                        .legs
                        .iter()
                        .map(|leg| {
                            area(
                                id,
                                depth,
                                Bounds::Segment(
                                    cell_center(entrance, depth, leg.run.cell(leg.run.start)),
                                    cell_center(entrance, depth, leg.run.cell(leg.run.end - 1)),
                                ),
                            )
                        })
                        .collect(),
                    None => vec![area(
                        id,
                        depth,
                        Bounds::Point(cell_center(entrance, depth, (prop.x, prop.z))),
                    )],
                };
                self.publish(
                    key,
                    areas,
                    vec![state.clone()],
                    vec![prop_gone(id, depth, prop_id)],
                    vec![state],
                );
            }
        }
    }

    pub(super) fn update_dungeon(&mut self, message: &ServerMessage) -> bool {
        match message {
            ServerMessage::DoorState { door, .. } if door.starts_with("dungeon:") => self
                .update_snapshot(door, message.clone(), |snapshot| {
                    *snapshot = vec![message.clone()]
                }),
            ServerMessage::DungeonPropBroken {
                entrance_id,
                depth,
                prop_id,
                ..
            }
            | ServerMessage::DungeonPropOpened {
                entrance_id,
                depth,
                prop_id,
            }
            | ServerMessage::DungeonCartPushed {
                entrance_id,
                depth,
                prop_id,
                ..
            } => self.update_snapshot(
                &format!("prop:{entrance_id}:{depth}:{prop_id}"),
                message.clone(),
                |snapshot| {
                    for entry in snapshot {
                        if let ServerMessage::DungeonPropState {
                            broken,
                            opened,
                            offset,
                            ..
                        } = entry
                        {
                            match message {
                                ServerMessage::DungeonPropBroken { .. } => *broken = true,
                                ServerMessage::DungeonCartPushed { offset: to, .. } => {
                                    *offset = *to
                                }
                                _ => *opened = true,
                            }
                        }
                    }
                },
            ),
            _ => return false,
        }
        true
    }
}
