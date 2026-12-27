//! Emoji, sticker and GIF panel: a popup over the emoji button or a column on
//! the right. Every section (pinned, recent, each pack) is a run of rows of
//! one height, so the list scrolls to any of them exactly.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use oxigram_core::actions::{self, ComposerMedia, StickerPack, Stickers};
use oxigram_core::tr;
use serde::{Deserialize, Serialize};
use slint::{Image, Model, ModelRc, SharedString, VecModel};

use crate::messages::Compose;
use crate::{AppWindow, PickerItem, PickerRow, PickerSection, format, menus, run, settings, tg, ui, with_app};

mod emoji;

/// Recent emoji kept; pinned ones and stickers have no limit.
const RECENT_EMOJI: usize = 32;
/// Packs loaded ahead for their icons.
const PREFETCH: usize = 60;
/// A library older than this is asked for again when the panel opens.
const STALE: Duration = Duration::from_secs(60);
/// Picture side in pixels.
const PICTURE: u32 = 112;

/// Kept per account, next to its settings.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    emoji: Vec<String>,
    recent: Vec<String>,
    stickers: Vec<Vec<u8>>,
    gifs: Vec<Vec<u8>>,
}

#[derive(Clone)]
enum Cell {
    Emoji(String),
    Media(Arc<ComposerMedia>),
    /// A sticker of pack N that is not loaded yet.
    Waiting(usize),
}

struct Pack {
    info: StickerPack,
    stickers: Option<Vec<Arc<ComposerMedia>>>,
    loading: bool,
}

#[derive(Default)]
struct State {
    /// Bumped on reset: late answers for another account are dropped.
    era: u64,
    saved: Option<Saved>,
    favourite: Vec<Arc<ComposerMedia>>,
    recent: Vec<Arc<ComposerMedia>>,
    packs: Vec<Pack>,
    gifs: Vec<Arc<ComposerMedia>>,
    stickers_at: Option<Instant>,
    gifs_at: Option<Instant>,
    images: HashMap<i64, Image>,
    fetching: HashSet<i64>,

    // What is on screen.
    tab: String,
    cells: Vec<Cell>,
    /// Row and column of every cell.
    at: Vec<(usize, usize)>,
    /// First cell and number of cells of every row (none for a title).
    spans: Vec<(usize, usize)>,
    rows: Vec<Rc<VecModel<PickerItem>>>,
    /// Section of every pack, for its icon.
    pack_section: HashMap<usize, usize>,
    pack_first: HashMap<usize, usize>,
    sections: Rc<VecModel<PickerSection>>,
    selected: i32,
}

thread_local! {
    static PICKER: RefCell<State> = RefCell::default();
}

pub fn wire(window: &AppWindow) {
    window.on_picker_load(load);
    window.on_picker_pick(pick);
    window.on_picker_pin(pin);
    window.on_picker_key(|direction| key(direction.as_str()));
    window.on_picker_append(|text, emoji| {
        let mut text = text.to_string();
        text.push_str(&emoji);
        let len = text.len() as i32;
        if let Some(ui) = ui() {
            ui.invoke_insert_picker_text(text.into(), len);
        }
    });
    window.on_picker_thumb(|index| {
        slint::Timer::single_shot(Duration::ZERO, move || wanted(index));
    });
}

/// Forgets everything of the account.
pub fn reset() {
    PICKER.with_borrow_mut(|state| {
        *state = State { era: state.era.wrapping_add(1), ..Default::default() };
    });
    if let Some(ui) = ui() {
        ui.set_picker_open(false);
        ui.set_picker_rows(Default::default());
        ui.set_picker_sections(Default::default());
        ui.set_picker_note(Default::default());
    }
}

/// Another chat: the popup goes, the docked column stays.
pub fn chat_changed() {
    if let Some(ui) = ui()
        && !ui.get_picker_docked()
    {
        ui.set_picker_open(false);
    }
}

/// The chat was closed.
pub fn close() {
    if let Some(ui) = ui() {
        ui.set_picker_open(false);
    }
}

fn saved_path() -> Option<std::path::PathBuf> {
    settings::dir().map(|dir| dir.join("picker.json"))
}

fn saved(state: &mut State) -> &mut Saved {
    state.saved.get_or_insert_with(|| {
        saved_path()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    })
}

fn store(state: &mut State) {
    let Some(path) = saved_path() else { return };
    if let Ok(bytes) = serde_json::to_vec(saved(state))
        && let Err(err) = oxigram_core::vault::write_atomic(&path, &bytes)
    {
        menus::toast(&err.to_string());
    }
}

fn columns(tab: &str) -> usize {
    match tab {
        "emoji" => 8,
        "stickers" => 5,
        _ => 3,
    }
}

/// The pinned items, with a current copy from the library where there is one.
fn pinned(bytes: &[Vec<u8>], library: &[&[Arc<ComposerMedia>]]) -> Vec<Cell> {
    bytes
        .iter()
        .filter_map(|bytes| ComposerMedia::from_bytes(bytes))
        .map(|media| {
            let fresh = library.iter().flat_map(|list| list.iter()).find(|m| m.id == media.id);
            Cell::Media(fresh.cloned().unwrap_or_else(|| Arc::new(media)))
        })
        .collect()
}

/// Section title, its sign in the strip, its cells and the pack it shows.
type Section = (String, String, Vec<Cell>, Option<usize>);

fn sections(state: &mut State) -> Vec<Section> {
    let emoji_cells = |list: &[String]| list.iter().cloned().map(Cell::Emoji).collect::<Vec<_>>();
    let media_cells = |list: &[Arc<ComposerMedia>]| list.iter().cloned().map(Cell::Media).collect::<Vec<_>>();
    saved(state);
    let Some(saved) = &state.saved else { return Vec::new() };
    let mut out: Vec<Section> = Vec::new();
    let mut add = |title: String, sign: &str, cells: Vec<Cell>, pack: Option<usize>| {
        if !cells.is_empty() {
            out.push((title, sign.to_owned(), cells, pack));
        }
    };
    match state.tab.as_str() {
        "emoji" => {
            add(tr!("Pinned"), "📌", emoji_cells(&saved.emoji), None);
            add(tr!("Recent"), "🕘", emoji_cells(&saved.recent), None);
            for (title, list) in emoji::categories() {
                let sign = list.split_whitespace().next().unwrap_or("");
                let cells = list.split_whitespace().map(|e| Cell::Emoji(e.to_owned())).collect();
                add(title, sign, cells, None);
            }
        }
        "stickers" => {
            let mut library: Vec<&[Arc<ComposerMedia>]> = vec![&state.recent, &state.favourite];
            library.extend(state.packs.iter().filter_map(|p| p.stickers.as_deref()));
            add(tr!("Pinned"), "📌", pinned(&saved.stickers, &library), None);
            add(tr!("Telegram favourites"), "⭐", media_cells(&state.favourite), None);
            add(tr!("Recent"), "🕘", media_cells(&state.recent), None);
            for (index, pack) in state.packs.iter().enumerate() {
                let cells = match &pack.stickers {
                    Some(stickers) => media_cells(stickers),
                    None => vec![Cell::Waiting(index); pack.info.count],
                };
                let sign: String = pack.info.title.chars().take(1).collect();
                add(pack.info.title.clone(), &sign, cells, Some(index));
            }
        }
        _ => {
            add(tr!("Pinned"), "📌", pinned(&saved.gifs, &[&state.gifs]), None);
            add(tr!("Saved GIFs"), "🎞", media_cells(&state.gifs), None);
        }
    }
    out
}

fn item(state: &State, index: usize, cell: &Cell) -> PickerItem {
    let mut item = PickerItem { index: index as i32, ..Default::default() };
    match cell {
        Cell::Emoji(emoji) => item.label = emoji.into(),
        Cell::Media(media) => {
            item.remote = true;
            item.label = if media.label.is_empty() { "GIF".into() } else { media.label.as_str().into() };
            if let Some(image) = state.images.get(&media.id) {
                item.image = image.clone();
                item.ready = true;
            }
        }
        Cell::Waiting(_) => item.remote = true,
    }
    item
}

/// Lays the current tab out and hands it to the window.
fn build() {
    let Some(ui) = ui() else { return };
    let (rows, strip) = PICKER.with_borrow_mut(|state| {
        let columns = columns(&state.tab);
        let list = sections(state);
        state.cells.clear();
        state.at.clear();
        state.spans.clear();
        state.rows.clear();
        state.pack_section.clear();
        state.pack_first.clear();
        let mut rows = Vec::new();
        let mut strip = Vec::new();
        for (title, sign, cells, pack) in list {
            if let Some(pack) = pack {
                state.pack_section.insert(pack, strip.len());
                state.pack_first.insert(pack, state.cells.len());
            }
            let icon = pack
                .and_then(|p| state.packs[p].stickers.as_ref()?.first())
                .and_then(|m| state.images.get(&m.id))
                .cloned();
            strip.push(PickerSection {
                title: title.as_str().into(),
                sign: sign.into(),
                ready: icon.is_some(),
                image: icon.unwrap_or_default(),
                row: rows.len() as i32,
            });
            let empty = Rc::new(VecModel::<PickerItem>::default());
            state.rows.push(empty.clone());
            state.spans.push((state.cells.len(), 0));
            rows.push(PickerRow { title: title.into(), items: ModelRc::from(empty) });
            for group in cells.chunks(columns) {
                let first = state.cells.len();
                let mut items = Vec::new();
                for (column, cell) in group.iter().enumerate() {
                    items.push(item(state, state.cells.len(), cell));
                    state.at.push((rows.len(), column));
                    state.cells.push(cell.clone());
                }
                let model = Rc::new(VecModel::from(items));
                state.rows.push(model.clone());
                state.spans.push((first, group.len()));
                rows.push(PickerRow { title: SharedString::new(), items: ModelRc::from(model) });
            }
        }
        state.selected = -1;
        state.sections = Rc::new(VecModel::from(strip));
        (rows, state.sections.clone())
    });
    ui.set_picker_selected(-1);
    ui.set_picker_sections(ModelRc::from(strip));
    ui.set_picker_rows(ModelRc::new(VecModel::from(rows)));
}

/// The window, if it still shows the panel of the same account.
fn window(era: u64) -> Option<AppWindow> {
    (PICKER.with_borrow(|state| state.era) == era).then(ui).flatten()
}

fn load(tab: SharedString) {
    let Some(ui) = ui() else { return };
    ui.set_picker_tab(tab.clone());
    ui.set_picker_open(true);
    ui.set_picker_note(Default::default());
    let (era, known, fresh) = PICKER.with_borrow_mut(|state| {
        state.tab = tab.to_string();
        let at = if tab == "stickers" { state.stickers_at } else { state.gifs_at };
        (state.era, at.is_some(), at.is_some_and(|at| at.elapsed() < STALE))
    });
    build();
    if tab == "emoji" || fresh {
        return;
    }
    if !known {
        ui.set_picker_note(tr!("Loading…").into());
    }
    if tab == "stickers" {
        run(async { actions::sticker_library(tg()).await }, move |result| {
            let Some(ui) = window(era) else { return };
            match result {
                Ok(library) => {
                    keep_stickers(library);
                    if ui.get_picker_tab() == "stickers" {
                        note(&ui, tr!("No stickers found"));
                        build();
                    }
                    if !known {
                        prefetch(0, era);
                    }
                }
                Err(err) => ui.set_picker_note(format::error(&err).into()),
            }
        });
    } else {
        run(async { actions::saved_gifs(tg()).await }, move |result| {
            let Some(ui) = window(era) else { return };
            match result {
                Ok(gifs) => {
                    PICKER.with_borrow_mut(|state| {
                        state.gifs = gifs.into_iter().map(Arc::new).collect();
                        state.gifs_at = Some(Instant::now());
                    });
                    if ui.get_picker_tab() == "gifs" {
                        note(&ui, tr!("No saved GIFs"));
                        build();
                    }
                }
                Err(err) => ui.set_picker_note(format::error(&err).into()),
            }
        });
    }
}

/// "Nothing here", unless the list has something.
fn note(ui: &AppWindow, empty: String) {
    let nothing = PICKER.with_borrow_mut(|state| sections(state).is_empty());
    ui.set_picker_note(if nothing { empty } else { String::new() }.into());
}

fn keep_stickers(library: Stickers) {
    PICKER.with_borrow_mut(|state| {
        state.favourite = library.favourite.into_iter().map(Arc::new).collect();
        state.recent = library.recent.into_iter().map(Arc::new).collect();
        let mut loaded: HashMap<i64, Vec<Arc<ComposerMedia>>> =
            state.packs.drain(..).filter_map(|p| Some((p.info.id, p.stickers?))).collect();
        state.packs = library
            .packs
            .into_iter()
            .map(|info| Pack { stickers: loaded.remove(&info.id), loading: false, info })
            .collect();
        state.stickers_at = Some(Instant::now());
    });
}

/// Loads packs one after another, so that the strip gets its icons.
fn prefetch(pack: usize, era: u64) {
    if window(era).is_none() || pack >= PREFETCH || PICKER.with_borrow(|s| pack >= s.packs.len()) {
        return;
    }
    load_pack(pack, move || {
        slint::Timer::single_shot(Duration::from_millis(150), move || prefetch(pack + 1, era));
    });
}

fn load_pack(index: usize, then: impl FnOnce() + Send + 'static) {
    let job = PICKER.with_borrow_mut(|state| {
        let era = state.era;
        let pack = state.packs.get_mut(index)?;
        if pack.loading {
            return None;
        }
        if pack.stickers.is_some() {
            return Some((None, era));
        }
        pack.loading = true;
        Some((Some(pack.info.clone()), era))
    });
    match job {
        None => {}
        Some((None, _)) => then(),
        Some((Some(info), era)) => {
            let id = info.id;
            run(async move { actions::sticker_pack(tg(), &info).await }, move |result| {
                if window(era).is_none() {
                    return;
                }
                let arrived = PICKER.with_borrow_mut(|state| {
                    let pack = state.packs.get_mut(index).filter(|p| p.info.id == id)?;
                    pack.loading = false;
                    pack.stickers = Some(result.ok()?.into_iter().map(Arc::new).collect());
                    Some(())
                });
                if arrived.is_some() {
                    fill_pack(index);
                }
                then();
            });
        }
    }
}

/// Puts a loaded pack into its placeholders, without moving the list.
fn fill_pack(index: usize) {
    let fetch = PICKER.with_borrow_mut(|state| {
        let mut fetch = Vec::new();
        let Some(stickers) = state.packs.get(index).and_then(|p| p.stickers.clone()) else { return fetch };
        // The strip shows the pack's first sticker.
        fetch.extend(stickers.first().cloned());
        if state.tab != "stickers" {
            return fetch;
        }
        let Some(&first) = state.pack_first.get(&index) else { return fetch };
        for (offset, media) in stickers.iter().enumerate() {
            let cell = first + offset;
            if !matches!(state.cells.get(cell), Some(Cell::Waiting(p)) if *p == index) {
                break;
            }
            state.cells[cell] = Cell::Media(media.clone());
            let (row, column) = state.at[cell];
            let asked = state.rows[row].row_data(column).is_some_and(|i| i.requested);
            let mut new = item(state, cell, &state.cells[cell]);
            new.requested = asked;
            state.rows[row].set_row_data(column, new);
            if asked {
                fetch.push(media.clone());
            }
        }
        fetch
    });
    for media in fetch {
        fetch_picture(media);
    }
}

/// A cell came on screen.
fn wanted(index: i32) {
    let Ok(index) = usize::try_from(index) else { return };
    let cell = PICKER.with_borrow(|state| {
        let cell = state.cells.get(index)?.clone();
        let &(row, column) = state.at.get(index)?;
        let mut item = state.rows.get(row)?.row_data(column)?;
        item.requested = true;
        state.rows.get(row)?.set_row_data(column, item);
        Some(cell)
    });
    match cell {
        Some(Cell::Media(media)) => fetch_picture(media),
        Some(Cell::Waiting(pack)) => load_pack(pack, || {}),
        _ => {}
    }
}

fn fetch_picture(media: Arc<ComposerMedia>) {
    let (era, id) = (PICKER.with_borrow(|s| s.era), media.id);
    let new = PICKER.with_borrow_mut(|state| !state.images.contains_key(&id) && state.fetching.insert(id));
    if !new {
        show_picture(id);
        return;
    }
    run(
        async move {
            let path = actions::composer_thumbnail(tg(), &media).await.ok()?;
            tokio::task::spawn_blocking(move || {
                let image = crate::pictures::open_image(path).ok()?;
                Some(image.thumbnail(PICTURE, PICTURE).to_rgba8())
            })
            .await
            .ok()
            .flatten()
        },
        move |result| {
            let Some(result) = result else { return };
            if window(era).is_none() {
                return;
            }
            let pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                result.as_raw(),
                result.width(),
                result.height(),
            );
            PICKER.with_borrow_mut(|state| state.images.insert(id, Image::from_rgba8(pixels)));
            show_picture(id);
        },
    );
}

/// Puts a picture that has arrived everywhere it belongs.
fn show_picture(id: i64) {
    PICKER.with_borrow(|state| {
        let Some(image) = state.images.get(&id) else { return };
        for (cell, &(row, column)) in state.cells.iter().zip(&state.at) {
            if matches!(cell, Cell::Media(m) if m.id == id)
                && let Some(mut item) = state.rows[row].row_data(column)
                && !item.ready
            {
                item.image = image.clone();
                item.ready = true;
                state.rows[row].set_row_data(column, item);
            }
        }
        if state.tab != "stickers" {
            return;
        }
        for (&pack, &section) in &state.pack_section {
            let first = state.packs.get(pack).and_then(|p| p.stickers.as_ref()?.first());
            if first.is_some_and(|m| m.id == id)
                && let Some(mut entry) = state.sections.row_data(section)
                && !entry.ready
            {
                entry.image = image.clone();
                entry.ready = true;
                state.sections.set_row_data(section, entry);
            }
        }
    });
}

/// Right click: pins the item, or unpins a pinned one.
fn pin(index: i32) {
    let changed = PICKER.with_borrow_mut(|state| {
        let cell = state.cells.get(usize::try_from(index).ok()?)?.clone();
        let tab = state.tab.clone();
        let saved_lists = saved(state);
        let added = match cell {
            Cell::Emoji(emoji) => toggle(&mut saved_lists.emoji, |e| *e == emoji, || emoji.clone()),
            Cell::Media(media) => {
                let list = if tab == "gifs" { &mut saved_lists.gifs } else { &mut saved_lists.stickers };
                toggle(list, |b| ComposerMedia::from_bytes(b).is_some_and(|m| m.id == media.id), || media.to_bytes())
            }
            Cell::Waiting(_) => return None,
        };
        store(state);
        Some(added)
    });
    if let Some(added) = changed {
        menus::toast(if added { tr!("Pinned to the top") } else { tr!("Unpinned") });
        build();
    }
}

/// Removes the matching entry, or puts a new one first. True: added.
fn toggle<T>(list: &mut Vec<T>, matches: impl Fn(&T) -> bool, new: impl FnOnce() -> T) -> bool {
    match list.iter().position(matches) {
        Some(at) => {
            list.remove(at);
            false
        }
        None => {
            list.insert(0, new());
            true
        }
    }
}

/// Arrows move the highlight over the cells, Enter picks. False: not ours.
fn key(direction: &str) -> bool {
    let Some(ui) = ui() else { return false };
    let (selected, row) = PICKER.with_borrow_mut(|state| {
        if direction == "enter" || state.cells.is_empty() {
            return (state.selected, None);
        }
        let last = state.cells.len() - 1;
        let next = match usize::try_from(state.selected) {
            Err(_) => 0,
            Ok(now) => match direction {
                "left" => now.saturating_sub(1),
                "right" => (now + 1).min(last),
                _ => {
                    let (row, column) = state.at[now.min(last)];
                    let has_cells = |r: &usize| state.spans[*r].1 > 0;
                    let target = if direction == "up" {
                        (0..row).rev().find(has_cells)
                    } else {
                        (row + 1..state.spans.len()).find(has_cells)
                    };
                    target.map_or(now, |r| state.spans[r].0 + column.min(state.spans[r].1 - 1))
                }
            },
        };
        state.selected = next as i32;
        (state.selected, Some(state.at[next].0))
    });
    if direction == "enter" {
        if selected < 0 {
            return false;
        }
        pick(selected);
        return true;
    }
    let Some(row) = row else { return false };
    ui.set_picker_selected(selected);
    ui.set_picker_selected_row(row as i32);
    ui.set_picker_serial(ui.get_picker_serial().wrapping_add(1));
    true
}

fn pick(index: i32) {
    let cell = PICKER.with_borrow(|state| state.cells.get(usize::try_from(index).ok()?).cloned());
    let media = match cell {
        Some(Cell::Media(media)) => media,
        Some(Cell::Emoji(emoji)) => {
            PICKER.with_borrow_mut(|state| {
                let recent = &mut saved(state).recent;
                recent.retain(|e| *e != emoji);
                recent.insert(0, emoji.clone());
                recent.truncate(RECENT_EMOJI);
                store(state);
            });
            if let Some(ui) = ui() {
                ui.invoke_append_emoji(emoji.into());
            }
            return;
        }
        _ => return,
    };
    let Some(Some((peer, generation, reply))) = with_app(|app| {
        let window = app.ui.upgrade()?;
        if !window.get_chat_can_post()
            || !window.get_picker_open()
            || matches!(app.compose, Compose::Edit(_))
        {
            return None;
        }
        let reply = match app.compose {
            Compose::Reply(id) => Some(id),
            _ => None,
        };
        // The column stays for the next one.
        if !window.get_picker_docked() {
            window.set_picker_open(false);
        }
        Some((app.chat?, app.generation, reply))
    }) else {
        return;
    };
    PICKER.with_borrow_mut(|state| {
        if state.tab == "stickers" {
            state.recent.retain(|m| m.id != media.id);
            state.recent.insert(0, media.clone());
        }
    });
    run(
        async move { actions::send_picker_media(tg(), peer, reply, &media).await },
        move |result| match result {
            Ok(row) => with_app(|app| {
                if app.generation == generation && app.chat == Some(peer) {
                    app.add_message(row);
                    if reply.is_some_and(|id| matches!(app.compose, Compose::Reply(current) if current == id)) {
                        app.compose = Compose::None;
                        if let Some(ui) = app.ui.upgrade() {
                            ui.set_bar_mode(Default::default());
                        }
                    }
                }
            })
            .unwrap_or_default(),
            Err(err) => menus::toast(&format::error(&err)),
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinning_twice_unpins() {
        let mut list = vec!["a".to_owned()];
        assert!(toggle(&mut list, |e| e == "b", || "b".to_owned()));
        assert_eq!(list, ["b", "a"]);
        assert!(!toggle(&mut list, |e| e == "b", || "b".to_owned()));
        assert_eq!(list, ["a"]);
    }
}
