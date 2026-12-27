//! Link previews and Instant View, both asked of Telegram: its servers fetch
//! the site, and the pictures come from them too, so the site never sees the
//! user's address.

use grammers_client::tl;

use crate::error::UiError;
use crate::media::{self, ImageSource};
use crate::store::chats::Entity;
use crate::tg::Telegram;

/// What Telegram knows about a link.
#[derive(Default)]
pub struct Article {
    pub site: String,
    pub title: String,
    pub description: String,
    pub image: Option<Picture>,
    /// The Instant View page; empty when the site has none.
    pub blocks: Vec<Block>,
}

/// A picture of a page, still on Telegram's servers.
pub struct Picture {
    id: i64,
    source: ImageSource,
}

/// One block of a page, flattened to what the reader draws.
#[derive(Default)]
pub struct Block {
    /// "title", "header", "text", "quote", "code", "note" or "divider";
    /// a picture has its own field and a "note" caption.
    pub kind: &'static str,
    pub text: String,
    /// Links inside `text`, offsets in UTF-16 units.
    pub links: Vec<Entity>,
    pub image: Option<Picture>,
}

/// The preview of `url` and its Instant View page, if there is one.
pub async fn article(tg: &Telegram, url: &str) -> Result<Article, UiError> {
    let handles = tg.handles().await?;
    let answer = handles
        .client
        .invoke(&tl::functions::messages::GetWebPage { url: url.to_owned(), hash: 0 })
        .await?;
    let tl::enums::messages::WebPage::Page(answer) = answer;
    let tl::enums::WebPage::Page(page) = answer.webpage else {
        return Ok(Article::default());
    };
    let mut article = Article {
        site: page.site_name.unwrap_or_default(),
        title: page.title.unwrap_or_default(),
        description: page.description.unwrap_or_default(),
        image: page.photo.as_ref().and_then(picture),
        blocks: Vec::new(),
    };
    if let Some(tl::enums::Page::Page(view)) = page.cached_page {
        let photos = view.photos;
        for block in &view.blocks {
            flatten(block, &photos, &mut article.blocks);
        }
    }
    Ok(article)
}

/// Path of a page picture, downloading it on first use.
pub async fn picture_file(tg: &Telegram, picture: Picture) -> Result<String, UiError> {
    let path = tg.cache_dir.join("web").join(format!("{}.{}", picture.id, picture.source.ext));
    if !path.is_file() {
        let handles = tg.handles().await?;
        let _permit = tg.downloads.acquire().await.map_err(UiError::internal)?;
        media::fetch(&handles.client, &picture.source, &path).await?;
    }
    Ok(path.to_string_lossy().into_owned())
}

fn picture(photo: &tl::enums::Photo) -> Option<Picture> {
    let tl::enums::Photo::Photo(inner) = photo else { return None };
    Some(Picture { id: inner.id, source: media::photo_thumbnail(photo)? })
}

/// Text and its links, collected from nested rich text.
#[derive(Default)]
struct Rich {
    text: String,
    links: Vec<Entity>,
    units: i32,
}

impl Rich {
    fn push(&mut self, text: &str) {
        self.units += text.encode_utf16().count() as i32;
        self.text.push_str(text);
    }

    fn add(&mut self, rich: &tl::enums::RichText) {
        use tl::enums::RichText as R;
        match rich {
            R::TextEmpty | R::TextImage(_) => {}
            R::TextPlain(t) => self.push(&t.text),
            R::TextConcat(t) => t.texts.iter().for_each(|part| self.add(part)),
            R::TextUrl(t) => {
                let start = self.units;
                self.add(&t.text);
                self.links.push(Entity {
                    kind: "textUrl".into(),
                    offset: start,
                    length: self.units - start,
                    target: Some(t.url.clone()),
                });
            }
            R::TextBold(t) => self.add(&t.text),
            R::TextItalic(t) => self.add(&t.text),
            R::TextUnderline(t) => self.add(&t.text),
            R::TextStrike(t) => self.add(&t.text),
            R::TextFixed(t) => self.add(&t.text),
            R::TextEmail(t) => self.add(&t.text),
            R::TextSubscript(t) => self.add(&t.text),
            R::TextSuperscript(t) => self.add(&t.text),
            R::TextMarked(t) => self.add(&t.text),
            R::TextPhone(t) => self.add(&t.text),
            R::TextAnchor(t) => self.add(&t.text),
            R::TextMath(t) => self.push(&t.source),
            R::TextCustomEmoji(t) => self.push(&t.alt),
            R::TextSpoiler(t) => self.add(&t.text),
            R::TextMention(t) => self.add(&t.text),
            R::TextHashtag(t) => self.add(&t.text),
            R::TextBotCommand(t) => self.add(&t.text),
            R::TextCashtag(t) => self.add(&t.text),
            R::TextAutoUrl(t) => self.add(&t.text),
            R::TextAutoEmail(t) => self.add(&t.text),
            R::TextAutoPhone(t) => self.add(&t.text),
            R::TextBankCard(t) => self.add(&t.text),
            R::TextMentionName(t) => self.add(&t.text),
            R::TextDate(t) => self.add(&t.text),
            R::TextDiff(t) => self.add(&t.text),
            R::TextButton(t) => self.add(&t.text),
            R::TextTonAddress(t) => self.add(&t.text),
        }
    }
}

fn text_block(out: &mut Vec<Block>, kind: &'static str, prefix: &str, rich: &tl::enums::RichText) {
    let mut collected = Rich::default();
    collected.push(prefix);
    collected.add(rich);
    if collected.text.len() > prefix.len() {
        out.push(Block { kind, text: collected.text, links: collected.links, image: None });
    }
}

fn caption(out: &mut Vec<Block>, caption: &tl::enums::PageCaption) {
    let tl::enums::PageCaption::Caption(caption) = caption;
    text_block(out, "note", "", &caption.text);
}

fn flatten(block: &tl::enums::PageBlock, photos: &[tl::enums::Photo], out: &mut Vec<Block>) {
    use tl::enums::PageBlock as B;
    match block {
        B::Title(b) => text_block(out, "title", "", &b.text),
        B::Subtitle(b) => text_block(out, "header", "", &b.text),
        B::Header(b) => text_block(out, "header", "", &b.text),
        B::Subheader(b) => text_block(out, "header", "", &b.text),
        B::Heading1(b) => text_block(out, "header", "", &b.text),
        B::Heading2(b) => text_block(out, "header", "", &b.text),
        B::Heading3(b) => text_block(out, "header", "", &b.text),
        B::Heading4(b) => text_block(out, "header", "", &b.text),
        B::Heading5(b) => text_block(out, "header", "", &b.text),
        B::Heading6(b) => text_block(out, "header", "", &b.text),
        B::Kicker(b) => text_block(out, "note", "", &b.text),
        B::AuthorDate(b) => text_block(out, "note", "", &b.author),
        B::Paragraph(b) => text_block(out, "text", "", &b.text),
        B::Footer(b) => text_block(out, "note", "", &b.text),
        B::Preformatted(b) => text_block(out, "code", "", &b.text),
        B::Blockquote(b) => text_block(out, "quote", "", &b.text),
        B::Pullquote(b) => text_block(out, "quote", "", &b.text),
        B::BlockquoteBlocks(b) => b.blocks.iter().for_each(|b| flatten(b, photos, out)),
        B::Divider => out.push(Block { kind: "divider", ..Block::default() }),
        B::Cover(b) => flatten(&b.cover, photos, out),
        B::Photo(b) => {
            let found = photos.iter().find(|p| matches!(p, tl::enums::Photo::Photo(p) if p.id == b.photo_id));
            if let Some(image) = found.and_then(picture) {
                out.push(Block { kind: "image", image: Some(image), ..Block::default() });
            }
            caption(out, &b.caption);
        }
        B::Collage(b) => b.items.iter().for_each(|b| flatten(b, photos, out)),
        B::Slideshow(b) => b.items.iter().for_each(|b| flatten(b, photos, out)),
        B::EmbedPost(b) => b.blocks.iter().for_each(|b| flatten(b, photos, out)),
        B::Details(b) => {
            text_block(out, "header", "", &b.title);
            b.blocks.iter().for_each(|b| flatten(b, photos, out));
        }
        B::List(b) => {
            for item in &b.items {
                match item {
                    tl::enums::PageListItem::Text(item) => text_block(out, "text", "•  ", &item.text),
                    tl::enums::PageListItem::Blocks(item) => item.blocks.iter().for_each(|b| flatten(b, photos, out)),
                }
            }
        }
        B::OrderedList(b) => {
            for (index, item) in b.items.iter().enumerate() {
                match item {
                    tl::enums::PageListOrderedItem::Text(item) => {
                        let number = item.num.clone().unwrap_or_else(|| (index + 1).to_string());
                        text_block(out, "text", &format!("{number}.  "), &item.text);
                    }
                    tl::enums::PageListOrderedItem::Blocks(item) => {
                        item.blocks.iter().for_each(|b| flatten(b, photos, out));
                    }
                }
            }
        }
        B::Table(b) => {
            text_block(out, "header", "", &b.title);
            for row in &b.rows {
                let tl::enums::PageTableRow::Row(row) = row;
                let mut line = Rich::default();
                for cell in &row.cells {
                    let tl::enums::PageTableCell::Cell(cell) = cell;
                    if !line.text.is_empty() {
                        line.push("  |  ");
                    }
                    if let Some(text) = &cell.text {
                        line.add(text);
                    }
                }
                out.push(Block { kind: "code", text: line.text, links: line.links, image: None });
            }
        }
        // Video, audio, maps and embedded frames would load from elsewhere.
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_keep_their_place_in_utf16() {
        let plain = |text: &str| tl::enums::RichText::TextPlain(tl::types::TextPlain { text: text.into() });
        let link = tl::enums::RichText::TextUrl(Box::new(tl::types::TextUrl {
            text: plain("сайт"),
            url: "https://example.com".into(),
            webpage_id: 0,
        }));
        let mut out = Vec::new();
        let rich = tl::enums::RichText::TextConcat(tl::types::TextConcat { texts: vec![plain("😀 наш "), link] });
        text_block(&mut out, "text", "", &rich);
        assert_eq!(out[0].text, "😀 наш сайт");
        assert_eq!((out[0].links[0].offset, out[0].links[0].length), (7, 4));
    }
}
