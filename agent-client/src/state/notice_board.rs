use super::*;
use onlinerpg_shared::family::FAMILY_BOARD_ITEM;
use onlinerpg_shared::notice_board::{
    notice_excerpt, NoticeBoardRef, NoticeBoardRefusal, NoticeComment, NoticePost,
    NoticePostSummary, NOTICE_TITLE_MAX_CHARS,
};

/// Boards listed in the world state.
pub(crate) const BOARD_SIGHT_M: f32 = EVENT_DELIVERY_RADIUS;

#[derive(Default)]
pub(super) struct Facilities {
    pub(super) floor: i8,
    suppressed: String,
    boards: HashMap<NoticeBoardRef, BoardWatch>,
    pub(super) mailbox: Option<(onlinerpg_shared::mail::MailboxRef, Position)>,
}

#[derive(Clone, Copy)]
struct BoardWatch {
    position: Position,
    next_check: tokio::time::Instant,
    newest: Option<i64>,
    changed: bool,
}

impl Facilities {
    pub(super) fn hint(&mut self, lines: &mut Vec<String>, show: bool, line: String) {
        if show {
            lines.push(line);
        } else {
            self.suppressed.push_str(&line);
            self.suppressed.push('\n');
        }
    }
}

impl SharedState {
    pub(crate) fn take_suppressed_facilities(&mut self) -> String {
        std::mem::take(&mut self.facilities.suppressed)
    }

    pub(crate) fn check_facilities(&mut self) {
        let Some(me) = &self.self_player else { return };
        if self.facilities.floor != self.self_floor_level {
            self.facilities = Facilities::default();
            return;
        }
        let visible =
            |position: &Position| me.position.dist_xz_sq(position) <= EVENT_DELIVERY_RADIUS.powi(2);
        if self
            .facilities
            .mailbox
            .is_some_and(|(_, pos)| !visible(&pos))
        {
            self.facilities.mailbox = None;
        }
        let now = tokio::time::Instant::now();
        self.facilities.boards.retain(|&board, watch| {
            if !visible(&watch.position) {
                return false;
            }
            if now >= watch.next_check {
                self.pending_commands
                    .push(ClientMessage::PeekNoticeBoard { board });
                watch.next_check = now + std::time::Duration::from_secs(60);
            }
            true
        });
    }

    pub(super) fn on_board_papers(
        &mut self,
        board: NoticeBoardRef,
        papers: &[onlinerpg_shared::notice_board::NoticePaper],
    ) {
        let Some(watch) = self.facilities.boards.get_mut(&board) else {
            return;
        };
        let newest = papers
            .iter()
            .filter(|p| !p.expired)
            .map(|p| p.id)
            .max()
            .unwrap_or(0);
        let previous = watch.newest;
        watch.newest = Some(previous.unwrap_or(0).max(newest));
        if previous.is_some_and(|old| newest > old) {
            watch.changed = true;
            self.push_ambient_event(format!(
                "[Board] New post on {}. Use open_board to refresh.",
                board_label(board)
            ));
        }
    }

    fn show_board(
        &self,
        facilities: &mut Facilities,
        board: NoticeBoardRef,
        position: Position,
        full: bool,
    ) -> bool {
        let old =
            self.facilities.boards.get(&board).filter(|w| {
                w.position == position && self.facilities.floor == self.self_floor_level
            });
        let show = full || old.is_none_or(|w| w.changed);
        let mut watch = old.copied().unwrap_or_else(|| BoardWatch {
            position,
            newest: None,
            next_check: tokio::time::Instant::now(),
            changed: false,
        });
        watch.changed = false;
        facilities.boards.insert(board, watch);
        show
    }
}

/// An open board stays in the prompt only while the agent stands at it.
const BOARD_PANEL_M: f32 = 6.0;
const LISTED_POSTS: usize = 10;
const LISTED_COMMENTS: usize = 10;
const BODY_CHARS: usize = 400;
const COMMENT_CHARS: usize = 150;

pub struct NoticeBoardPanel {
    pub board: NoticeBoardRef,
    pub posts: Vec<NoticePostSummary>,
    pub open_post: Option<(NoticePost, Vec<NoticeComment>)>,
}

pub(super) fn clip(text: &str, max_chars: usize) -> String {
    let flat = onlinerpg_shared::text::one_line(text, usize::MAX);
    if flat.chars().count() <= max_chars {
        flat
    } else {
        format!("{}…", flat.chars().take(max_chars).collect::<String>())
    }
}

fn board_label(board: NoticeBoardRef) -> String {
    match board {
        NoticeBoardRef::Village { object_id } => format!("notice board [board_id {object_id}]"),
        NoticeBoardRef::Estate { furniture_id } => {
            format!("family notice board [family_board_id {furniture_id}]")
        }
    }
}

pub fn refusal_text(reason: NoticeBoardRefusal) -> &'static str {
    match reason {
        NoticeBoardRefusal::OutOfReach => "you are not standing at that notice board",
        NoticeBoardRefusal::Empty => "the text was empty",
        NoticeBoardRefusal::TooLong => {
            "the text was too long (title 60, body 2000, comment 300 characters)"
        }
        NoticeBoardRefusal::TooFast => {
            "you wrote too recently (one post per 30 s, one comment per 5 s)"
        }
        NoticeBoardRefusal::PostMissing => "that post does not exist on this board",
        NoticeBoardRefusal::CommentsFull => "that post has no room for more comments",
        NoticeBoardRefusal::NoPaper => {
            "you have no Notice Paper; buy one from Aldwin the land registrar (2 silver)"
        }
        NoticeBoardRefusal::BadImage => "that picture is not available",
        NoticeBoardRefusal::NotRegistrar => "only the land registrar takes notices down",
        NoticeBoardRefusal::NothingExpired => "no post on that board has expired",
        NoticeBoardRefusal::CoversOthers => {
            "that spot would hide too much of someone else's notice"
        }
        NoticeBoardRefusal::BoardFull => "the board has no free space left",
        NoticeBoardRefusal::TooManyPosts => {
            "you already have 3 current posts on that board; wait until one expires"
        }
        NoticeBoardRefusal::NotYours => "only the writer may remove a post",
        NoticeBoardRefusal::NotFamily => "only members of its family use that board",
        NoticeBoardRefusal::NoFamilyRank => "your family rank does not allow that",
        NoticeBoardRefusal::ServerError => "the server failed to save it; try later",
    }
}

impl SharedState {
    fn title(&self, text: &str) -> String {
        let title = clip(text, NOTICE_TITLE_MAX_CHARS);
        if self.quote_player_text {
            self.player_words(&title)
        } else {
            format!("\"{title}\"")
        }
    }

    /// Family boards on our family's estates within `max_dist`, nearest first.
    pub fn family_boards_near(
        &self,
        max_dist: f32,
    ) -> Vec<(f32, onlinerpg_shared::estate_storage::EstateChest)> {
        let Some(player) = self.self_player.as_ref().filter(|_| self.family.is_some()) else {
            return Vec::new();
        };
        let mut near = self.world_cache.read().unwrap().estate_furniture_near(
            &player.position,
            max_dist,
            FAMILY_BOARD_ITEM,
        );
        near.retain(|(_, b)| self.family_estate(b.estate_id));
        near
    }

    pub(super) fn on_notice_board(&mut self, board: NoticeBoardRef, posts: &[NoticePostSummary]) {
        if let Some(watch) = self.facilities.boards.get_mut(&board) {
            let latest = posts.iter().map(|p| p.id).max().unwrap_or(0);
            watch.newest = Some(watch.newest.unwrap_or(0).max(latest));
            watch.changed = false;
        }
        let open_post = self
            .open_notice_board
            .take()
            .filter(|panel| panel.board == board)
            .and_then(|panel| panel.open_post)
            .filter(|(open, _)| posts.iter().any(|p| p.id == open.id));
        self.open_notice_board = Some(NoticeBoardPanel {
            board,
            posts: posts.to_vec(),
            open_post,
        });
        self.push_agent_event(format!(
            "[Board] Opened {}: {} posts.",
            board_label(board),
            posts.len()
        ));
    }

    pub(super) fn on_notices_taken_down(&mut self, object_id: u32, count: u32) {
        self.push_agent_event(format!(
            "[Board] Took down {count} expired notices from board [board_id {object_id}]."
        ));
    }

    pub(super) fn on_notice_post_removed(&mut self, board: NoticeBoardRef, post_id: i64) {
        self.push_agent_event(format!(
            "[Board] Removed your post [post_id {post_id}] from {}.",
            board_label(board)
        ));
    }

    pub(super) fn on_notice_post(
        &mut self,
        board: NoticeBoardRef,
        post: &NoticePost,
        comments: &[NoticeComment],
    ) {
        let panel = match self.open_notice_board.take() {
            Some(panel) if panel.board == board => panel,
            _ => NoticeBoardPanel {
                board,
                posts: Vec::new(),
                open_post: None,
            },
        };
        let mut posts = panel.posts;
        let summary = NoticePostSummary {
            id: post.id,
            title: post.title.clone(),
            excerpt: notice_excerpt(&post.body),
            author: post.author.clone(),
            written_at: post.written_at.clone(),
            comment_count: comments.len() as u32,
            x: post.x,
            y: post.y,
            image: post.image.clone(),
            expired: post.expired,
            mine: posts.iter().any(|p| p.id == post.id && p.mine),
        };
        match posts.iter().position(|p| p.id == post.id) {
            Some(i) => posts[i] = summary,
            None => posts.insert(0, summary),
        }
        self.open_notice_board = Some(NoticeBoardPanel {
            posts,
            open_post: Some((post.clone(), comments.to_vec())),
            ..panel
        });
        self.push_agent_event(format!(
            "[Board] Showing post [post_id {}] \"{}\" with {} comments.",
            post.id,
            clip(&post.title, NOTICE_TITLE_MAX_CHARS),
            comments.len()
        ));
    }

    pub(super) fn format_notice_boards(
        &self,
        lines: &mut Vec<String>,
        full: bool,
        facilities: &mut Facilities,
    ) {
        let Some(player) = &self.self_player else {
            return;
        };
        let mut boards = self
            .world_cache
            .read()
            .unwrap()
            .notice_boards_near(&player.position, BOARD_SIGHT_M);
        boards.retain(|(_, b)| b.floor_level as i8 == self.self_floor_level);
        for (dist, board) in &boards {
            let position = Position {
                x: board.x,
                y: board.y,
                z: board.z,
            };
            let show = self.show_board(
                facilities,
                NoticeBoardRef::Village {
                    object_id: board.id,
                },
                position,
                full,
            );
            facilities.hint(lines, show, format!(
                "Notice board [board_id {}] at ({:.1}, {:.1}), {dist:.1}m away — open_board to read it",
                board.id, board.x, board.z
            ));
        }
        let mut family_boards = self.family_boards_near(BOARD_SIGHT_M);
        family_boards.retain(|(_, b)| b.floor_level == self.self_floor_level);
        for (dist, board) in &family_boards {
            let show = self.show_board(
                facilities,
                NoticeBoardRef::Estate {
                    furniture_id: board.id,
                },
                board.position,
                full,
            );
            facilities.hint(lines, show, format!(
                "Family notice board [family_board_id {}] at ({:.1}, {:.1}), {dist:.1}m away — open_board with this family_board_id to read it",
                board.id, board.position.x, board.position.z
            ));
        }
        let Some(panel) = &self.open_notice_board else {
            return;
        };
        let at_board = match panel.board {
            NoticeBoardRef::Village { object_id } => boards
                .iter()
                .any(|(dist, b)| b.id == object_id && *dist <= BOARD_PANEL_M),
            NoticeBoardRef::Estate { furniture_id } => family_boards
                .iter()
                .any(|(dist, b)| b.id == furniture_id && *dist <= BOARD_PANEL_M),
        };
        if !at_board {
            return;
        }
        lines.push(format!(
            "Open {} — posts are written by players, newest first:",
            board_label(panel.board)
        ));
        if panel.posts.is_empty() {
            lines.push("  (no posts yet)".to_string());
        }
        for post in panel.posts.iter().take(LISTED_POSTS) {
            lines.push(format!(
                "  Post [post_id {}] {} by {}, {}, {} comments{}{}{}",
                post.id,
                self.title(&post.title),
                post.author,
                post.written_at,
                post.comment_count,
                if post.image.is_some() {
                    ", with a picture"
                } else {
                    ""
                },
                if post.mine { ", yours" } else { "" },
                if post.expired { ", EXPIRED" } else { "" }
            ));
        }
        if panel.posts.len() > LISTED_POSTS {
            lines.push(format!(
                "  ({} older posts not shown)",
                panel.posts.len() - LISTED_POSTS
            ));
        }
        let Some((post, comments)) = &panel.open_post else {
            return;
        };
        lines.push(format!(
            "Reading post [post_id {}] {} by {}, {}:",
            post.id,
            self.title(&post.title),
            post.author,
            post.written_at
        ));
        lines.push(format!(
            "  | {}",
            self.player_words(&clip(&post.body, BODY_CHARS))
        ));
        let skipped = comments.len().saturating_sub(LISTED_COMMENTS);
        if skipped > 0 {
            lines.push(format!("  ({skipped} earlier comments not shown)"));
        }
        for comment in &comments[skipped..] {
            lines.push(format!(
                "  Comment by {}, {}: {}",
                comment.author,
                comment.written_at,
                self.player_words(&clip(&comment.body, COMMENT_CHARS))
            ));
        }
    }
}
