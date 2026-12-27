//! The window shown before a link is opened, and the Instant View reader.
//! Both show only what Telegram sends (see `oxigram_core::web`).

use std::cell::RefCell;
use std::rc::Rc;

use oxigram_core::web::{self, Article, Block, Picture};
use slint::{Image, Model, Rgba8Pixel, SharedPixelBuffer, VecModel};

use crate::{ReaderBlock, format, links, run, tg, ui};

/// Widest picture kept, in pixels.
const WIDEST: u32 = 1280;

thread_local! {
    /// The blocks of the link being looked at, until the reader takes them.
    static BLOCKS: RefCell<Vec<Block>> = RefCell::default();
    /// Counts links, so a late answer for an old one is dropped.
    static SERIAL: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub fn wire(ui: &crate::AppWindow) {
    ui.on_web_browser(browser);
    ui.on_web_read(read);
}

/// Asks what to do with `url`, showing its preview.
pub fn ask(url: &str) {
    let Some(ui) = ui() else { return };
    let serial = SERIAL.get() + 1;
    SERIAL.set(serial);
    BLOCKS.with_borrow_mut(Vec::clear);
    ui.set_web_url(url.into());
    ui.set_web_site("".into());
    ui.set_web_title("".into());
    ui.set_web_text("".into());
    ui.set_web_has_image(false);
    ui.set_web_can_read(false);
    ui.set_web_loading(true);
    ui.set_web_open(true);

    let url = url.to_owned();
    run(async move { web::article(tg(), &url).await }, move |result| {
        let Some(ui) = self::ui() else { return };
        if serial != SERIAL.get() {
            return;
        }
        ui.set_web_loading(false);
        match result {
            Ok(Article { site, title, description, image, blocks }) => {
                ui.set_web_site(site.into());
                ui.set_web_title(title.into());
                ui.set_web_text(description.into());
                ui.set_web_can_read(!blocks.is_empty());
                BLOCKS.set(blocks);
                if let Some(image) = image {
                    load(image, move |ui, image| {
                        if serial == SERIAL.get() {
                            ui.set_web_image(image);
                            ui.set_web_has_image(true);
                        }
                    });
                }
            }
            Err(err) => ui.set_web_text(format::error(&err).into()),
        }
    });
}

/// "Open in browser": the site sees the address from here on.
fn browser() {
    if let Some(ui) = ui() {
        ui.set_web_open(false);
        links::open_url(ui.get_web_url().as_str());
    }
}

/// Fills the reader with the page of the link in the window.
fn read() {
    let Some(ui) = ui() else { return };
    let blocks = BLOCKS.take();
    if blocks.is_empty() {
        return;
    }
    let model = Rc::new(VecModel::<ReaderBlock>::default());
    let mut pictures: Vec<(usize, Picture)> = Vec::new();
    for block in blocks {
        let rich = links::markdown(&block.text, &block.links)
            .and_then(|md| slint::StyledText::from_markdown(&md).ok());
        if let Some(picture) = block.image {
            pictures.push((model.row_count(), picture));
        }
        model.push(ReaderBlock {
            kind: block.kind.into(),
            text: block.text.into(),
            linked: rich.is_some(),
            rich: rich.unwrap_or_default(),
            image: Image::default(),
            has_image: false,
        });
    }
    ui.set_reader_url(ui.get_web_url());
    ui.set_reader_blocks(model.into());
    ui.set_web_open(false);
    ui.set_reader_open(true);

    let serial = SERIAL.get();
    for (row, picture) in pictures {
        load(picture, move |ui, image| {
            let model = ui.get_reader_blocks();
            if serial == SERIAL.get()
                && let Some(mut block) = model.row_data(row)
            {
                block.image = image;
                block.has_image = true;
                model.set_row_data(row, block);
            }
        });
    }
}

/// Downloads and decodes a picture, then hands it over on the UI thread.
fn load(picture: Picture, done: impl FnOnce(&crate::AppWindow, Image) + Send + 'static) {
    run(
        async move {
            let path = web::picture_file(tg(), picture).await.ok()?;
            tokio::task::spawn_blocking(move || decode(&path)).await.ok()?
        },
        move |pixels| {
            if let (Some(pixels), Some(ui)) = (pixels, ui()) {
                done(&ui, Image::from_rgba8(pixels));
            }
        },
    );
}

fn decode(path: &str) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let bytes = oxigram_core::vault::read_media(path.as_ref()).ok()?;
    let mut image = image::load_from_memory(&bytes).ok()?;
    if image.width() > WIDEST {
        image = image.thumbnail(WIDEST, WIDEST * 2);
    }
    let image = image.into_rgba8();
    Some(SharedPixelBuffer::clone_from_slice(image.as_raw(), image.width(), image.height()))
}
