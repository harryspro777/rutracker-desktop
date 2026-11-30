use std::collections::BTreeMap;

use chrono::{DateTime, Local};
use scraper::{ElementRef, Html, Selector};
use url::Url;

use crate::models::{
    Category, Comment, LoginPage, SearchItem, SearchPage, SearchQuery, TopicDetail,
};

fn sel(value: &str) -> Selector {
    Selector::parse(value).expect("static CSS selector must be valid")
}

pub fn parse_search(html: &str, forum_base: &Url, query: &SearchQuery) -> SearchPage {
    let document = Html::parse_document(html);
    let mut items = Vec::new();

    for row in document.select(&sel("#tor-tbl tbody tr")) {
        let Some(title_link) = row.select(&sel("a[data-topic_id]")).next().or_else(|| {
            row.select(&sel("td.t-title a[href*=\"viewtopic.php\"]"))
                .next()
        }) else {
            continue;
        };

        let href = title_link.attr("href").unwrap_or_default();
        let Some(id) = title_link
            .attr("data-topic_id")
            .and_then(parse_u64)
            .or_else(|| query_param_u64(href, "t"))
        else {
            continue;
        };

        let category_link = row.select(&sel("td.f-name a")).next();
        let category = category_link
            .map(|element| normalize_ws(&element.text().collect::<String>()))
            .unwrap_or_default();
        let forum_id = category_link
            .and_then(|element| element.attr("href"))
            .and_then(|href| query_param_u64(href, "f"))
            .map(|value| value as u32);

        let author = row
            .select(&sel("td.u-name a"))
            .next()
            .map(|element| normalize_ws(&element.text().collect::<String>()))
            .unwrap_or_default();

        let size_cell = row.select(&sel("td.tor-size")).next();
        let size_bytes = size_cell
            .and_then(|element| element.attr("data-ts_text"))
            .and_then(parse_u64)
            .unwrap_or(0);
        let size_human = size_cell
            .map(|element| {
                let text = element.text().collect::<String>();
                normalize_ws(
                    text.trim()
                        .trim_end_matches('↓')
                        .trim_end_matches('⇩')
                        .trim_end_matches('⬇'),
                )
            })
            .unwrap_or_default();

        let seeds = row
            .select(&sel("b.seedmed"))
            .next()
            .map(|element| element.text().collect::<String>())
            .and_then(|text| parse_u32(&text))
            .unwrap_or(0);
        let leeches = row
            .select(&sel("td.leechmed"))
            .next()
            .map(|element| element.text().collect::<String>())
            .and_then(|text| parse_u32(&text))
            .unwrap_or(0);
        let downloads = row
            .select(&sel("td.number-format"))
            .next()
            .map(|element| element.text().collect::<String>())
            .and_then(|text| parse_u32(&text))
            .unwrap_or(0);

        let date_cell = row.select(&sel("td[data-ts_text]")).last();
        let registered_ts = date_cell
            .and_then(|element| element.attr("data-ts_text"))
            .and_then(parse_i64);
        let registered = registered_ts
            .map(format_timestamp)
            .or_else(|| date_cell.map(|element| normalize_ws(&element.text().collect::<String>())))
            .unwrap_or_default();

        let status = row
            .select(&sel("span.tor-icon"))
            .next()
            .map(|element| {
                let class = element.attr("class").unwrap_or_default();
                if class.contains("tor-approved") {
                    "Проверено".to_string()
                } else if class.contains("tor-not-approved") {
                    "Не проверено".to_string()
                } else if class.contains("tor-needs-edit") {
                    "Требует правки".to_string()
                } else if class.contains("tor-closed") {
                    "Закрыто".to_string()
                } else {
                    element
                        .attr("title")
                        .map(normalize_ws)
                        .unwrap_or_else(|| "—".into())
                }
            })
            .unwrap_or_else(|| "—".into());

        let topic_url = absolute_url(forum_base, &format!("viewtopic.php?t={id}"));
        let download_url = absolute_url(forum_base, &format!("dl.php?t={id}"));

        items.push(SearchItem {
            id,
            title: normalize_ws(&title_link.text().collect::<String>()),
            category,
            forum_id,
            author,
            size_bytes,
            size_human,
            seeds,
            leeches,
            downloads,
            registered_ts,
            registered,
            status,
            topic_url,
            download_url,
        });
    }

    if query.only_seeded || query.min_seeds > 0 {
        let minimum = if query.only_seeded {
            query.min_seeds.max(1)
        } else {
            query.min_seeds
        };
        items.retain(|item| item.seeds >= minimum);
    }

    let total_pages = pagination_pages(&document, 50, query.page, !items.is_empty());
    let total_results = total_results(&document);

    SearchPage {
        items,
        page: query.page,
        page_size: 50,
        total_pages,
        total_results,
        query: query.clone(),
    }
}

pub fn parse_topic(html: &str, forum_base: &Url, topic_id: u64, page: u32) -> TopicDetail {
    let document = Html::parse_document(html);

    let title = document
        .select(&sel("#topic-title"))
        .next()
        .or_else(|| document.select(&sel("h1.maintitle a")).next())
        .map(|element| normalize_ws(&element.text().collect::<String>()))
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| format!("Раздача #{topic_id}"));

    let breadcrumbs: Vec<(String, Option<u64>)> = document
        .select(&sel("td.nav a[href*=\"viewforum.php?f=\"]"))
        .map(|element| {
            (
                normalize_ws(&element.text().collect::<String>()),
                element
                    .attr("href")
                    .and_then(|href| query_param_u64(href, "f")),
            )
        })
        .filter(|(name, _)| !name.is_empty())
        .collect();
    let category = breadcrumbs
        .iter()
        .map(|(name, _)| name.clone())
        .collect::<Vec<_>>()
        .join(" / ");
    let forum_id = breadcrumbs
        .iter()
        .rev()
        .find_map(|(_, id)| *id)
        .map(|id| id as u32);

    let stats_text = document
        .select(&sel("#t-tor-stats"))
        .next()
        .map(|element| normalize_ws(&element.text().collect::<String>()))
        .unwrap_or_default();

    let size_bytes = document
        .select(&sel("#tor-size-humn"))
        .next()
        .and_then(|element| element.attr("title"))
        .and_then(parse_u64)
        .unwrap_or(0);
    let size_human = document
        .select(&sel("#tor-size-humn"))
        .next()
        .map(|element| normalize_ws(&element.text().collect::<String>()))
        .unwrap_or_else(|| human_size(size_bytes));
    let seeds = document
        .select(&sel(".seed b"))
        .next()
        .map(|element| element.text().collect::<String>())
        .and_then(|text| parse_u32(&text))
        .unwrap_or(0);
    let leeches = document
        .select(&sel(".leech b"))
        .next()
        .map(|element| element.text().collect::<String>())
        .and_then(|text| parse_u32(&text))
        .unwrap_or(0);
    let downloads = number_after_label(&stats_text, &["torrent скачан:", "скачан:"]).unwrap_or(0);

    let posts: Vec<ElementRef<'_>> = document.select(&sel("tbody[id^=\"post_\"]")).collect();
    let first_post = posts.first().copied();
    let first_body = first_post
        .and_then(|post| post.select(&sel(".post_body")).next())
        .or_else(|| document.select(&sel(".post_body")).next());

    let registered = first_post
        .and_then(|post| post.select(&sel(".p-link")).next())
        .map(|element| normalize_ws(&element.text().collect::<String>()))
        .or_else(|| {
            let post_time = document.select(&sel(".post-time")).next();
            post_time.map(|element| normalize_ws(&element.text().collect::<String>()))
        })
        .unwrap_or_default();

    let author = first_post
        .and_then(|post| post.select(&sel(".nick-author a")).next())
        .or_else(|| first_post.and_then(|post| post.select(&sel(".nick-author")).next()))
        .map(|element| normalize_ws(&element.text().collect::<String>()))
        .unwrap_or_default();

    let raw_description = first_body
        .map(|element| element.inner_html())
        .unwrap_or_default();
    let description_html = sanitize_description(&raw_description, forum_base);
    let description_text = first_body
        .map(|element| normalize_ws(&element.text().collect::<String>()))
        .unwrap_or_default();

    let mut images = Vec::new();
    if let Some(body) = first_body {
        // RuTracker stores most description images as
        // `<var class="postImg" title="https://...">`; only a portion is
        // rendered with real <img> tags. Support both.
        let image_selector = sel("var.postImg[title], img[src]");
        for image in body.select(&image_selector) {
            let raw = if image.value().name() == "var" {
                image.attr("title")
            } else {
                image.attr("src")
            };
            let Some(raw) = raw else {
                continue;
            };
            let absolute = absolutize(forum_base, raw);
            if !is_interesting_image(&absolute) || images.contains(&absolute) {
                continue;
            }
            images.push(absolute);
            if images.len() >= 24 {
                break;
            }
        }
    }
    let poster = images.first().cloned();
    let media_info = extract_media_info(first_body, &description_text);

    let hash = document
        .select(&sel("#tor-hash"))
        .next()
        .map(|element| normalize_ws(&element.text().collect::<String>()))
        .filter(|value| !value.is_empty());
    let magnet = document
        .select(&sel("a.magnet-link"))
        .next()
        .and_then(|element| element.attr("href"))
        .map(str::to_owned);
    let torrent_url = document
        .select(&sel("a.dl-link[href*=\"dl.php?t=\"]"))
        .next()
        .or_else(|| document.select(&sel("a[href*=\"dl.php?t=\"]")).next())
        .and_then(|element| element.attr("href"))
        .map(|href| absolutize(forum_base, href))
        .unwrap_or_else(|| absolute_url(forum_base, &format!("dl.php?t={topic_id}")));

    let comments = posts
        .iter()
        .skip(if first_post.is_some() { 1 } else { 0 })
        .filter_map(|post| parse_comment(*post, forum_base))
        .collect::<Vec<_>>();

    let comments_pages = pagination_pages(&document, 30, page, !comments.is_empty());

    TopicDetail {
        id: topic_id,
        title,
        category,
        forum_id,
        author,
        size_bytes,
        size_human,
        seeds,
        leeches,
        downloads,
        registered,
        hash,
        magnet,
        torrent_url,
        description_html,
        description_text,
        poster,
        images,
        media_info,
        comments,
        comments_page: page,
        comments_pages,
    }
}

fn parse_comment(post: ElementRef<'_>, forum_base: &Url) -> Option<Comment> {
    let body = post.select(&sel(".post_body")).next()?;
    let raw = body.inner_html();
    let author = post
        .select(&sel(".nick-author a"))
        .next()
        .or_else(|| post.select(&sel(".nick-author")).next())
        .map(|element| normalize_ws(&element.text().collect::<String>()))
        .unwrap_or_else(|| "Гость".into());
    let date = post
        .select(&sel(".p-link"))
        .next()
        .map(|element| normalize_ws(&element.text().collect::<String>()))
        .unwrap_or_default();
    let avatar = post
        .select(&sel(".avatar img"))
        .next()
        .and_then(|element| element.attr("src"))
        .map(|src| absolutize(forum_base, src));
    let id = post
        .value()
        .attr("id")
        .and_then(|id| id.strip_prefix("post_"))
        .and_then(parse_u64)
        .or_else(|| {
            body.value()
                .attr("id")
                .and_then(|id| id.strip_prefix("p-"))
                .and_then(parse_u64)
        });
    let post_url = id.map(|id| absolute_url(forum_base, &format!("viewtopic.php?p={id}#{id}")));

    Some(Comment {
        id,
        author,
        date,
        avatar,
        body_html: sanitize_description(&raw, forum_base),
        post_url,
    })
}

pub fn parse_login_page(html: &str, forum_base: &Url) -> LoginPage {
    let document = Html::parse_document(html);
    let mut action = String::new();
    let mut hidden = BTreeMap::new();
    let mut captcha_image = None;

    for form in document.select(&sel("form")) {
        let has_login = form
            .select(&sel("input[name=\"login_username\"]"))
            .next()
            .is_some();
        if !has_login {
            continue;
        }
        action = form
            .attr("action")
            .map(|href| absolutize(forum_base, href))
            .unwrap_or_else(|| absolute_url(forum_base, "login.php"));
        for input in form.select(&sel("input[type=\"hidden\"]")) {
            let Some(name) = input.attr("name") else {
                continue;
            };
            let value = input.attr("value").unwrap_or_default();
            hidden.insert(name.to_owned(), value.to_owned());
        }
        captcha_image = form
            .select(&sel("img[src*=\"cap_code\"], img[src*=\"captcha\"]"))
            .next()
            .and_then(|element| element.attr("src"))
            .map(|src| absolutize(forum_base, src));
        break;
    }

    if action.is_empty() {
        action = absolute_url(forum_base, "login.php");
    }
    if captcha_image.is_none() {
        captcha_image = document
            .select(&sel("img[src*=\"cap_code\"], img[src*=\"captcha\"]"))
            .next()
            .and_then(|element| element.attr("src"))
            .map(|src| absolutize(forum_base, src));
    }

    LoginPage {
        action,
        hidden,
        captcha_image,
    }
}

/// Extracts the logged-in username from the forum header. RuTracker renders it
/// as a link to `profile.php?mode=viewprofile`.
pub fn parse_username(html: &str) -> Option<String> {
    let document = Html::parse_document(html);
    let selector = sel("a[href*=\"profile.php?mode=viewprofile\"]");
    document.select(&selector).find_map(|link| {
        let text = normalize_ws(&link.text().collect::<String>());
        if text.is_empty() || text.eq_ignore_ascii_case("профиль") {
            None
        } else {
            Some(text)
        }
    })
}

pub fn parse_categories(html: &str) -> Vec<Category> {
    let document = Html::parse_document(html);
    let Some(select) = document.select(&sel("select#fs-main")).next() else {
        return Vec::new();
    };

    let mut categories = Vec::new();
    for group in select.select(&sel("optgroup")) {
        let group_name = group
            .attr("label")
            .map(normalize_ws)
            .unwrap_or_else(|| "Разделы".into());
        for option in group.select(&sel("option")) {
            let Some(id) = option.attr("value") else {
                continue;
            };
            let raw = normalize_ws(&option.text().collect::<String>());
            let depth = if raw.starts_with("|-") { 1 } else { 0 };
            let name = raw.trim_start_matches("|-").trim().to_owned();
            if name.is_empty() {
                continue;
            }
            let class = option.attr("class").unwrap_or_default();
            categories.push(Category {
                id: id.to_owned(),
                name,
                group: group_name.clone(),
                depth,
                has_subforums: class.contains("has_sf") || class.contains("root_forum"),
            });
        }
    }

    if categories.is_empty() {
        for option in select.select(&sel("option")) {
            let Some(id) = option.attr("value") else {
                continue;
            };
            let raw = normalize_ws(&option.text().collect::<String>());
            let name = raw.trim_start_matches("|-").trim().to_owned();
            if name.is_empty() {
                continue;
            }
            categories.push(Category {
                id: id.to_owned(),
                name,
                group: "Разделы".into(),
                depth: 0,
                has_subforums: false,
            });
        }
    }
    categories
}

pub fn sanitize_description(raw: &str, forum_base: &Url) -> String {
    let raw = expand_post_images(raw);
    let mut builder = ammonia::Builder::default();
    builder.add_tags([
        "img", "table", "thead", "tbody", "tfoot", "tr", "td", "th", "pre", "code", "details",
        "summary", "hr", "center", "font", "u", "s", "del", "ins", "sub", "sup",
    ]);
    builder.add_tag_attributes("a", ["href", "title", "target"]);
    builder.add_tag_attributes("img", ["src", "alt", "title", "width", "height", "loading"]);
    builder.add_tag_attributes("table", ["border", "cellpadding", "cellspacing", "width"]);
    builder.add_tag_attributes("td", ["colspan", "rowspan", "align", "valign", "width"]);
    builder.add_tag_attributes("th", ["colspan", "rowspan", "align", "valign", "width"]);
    builder.add_generic_attributes(["class", "title"]);
    builder.url_schemes(["http", "https", "magnet", "mailto"].into_iter().collect());
    builder.link_rel(Some("noopener noreferrer"));
    let cleaned = builder.clean(&raw).to_string();
    rewrite_urls(&cleaned, forum_base)
}

/// RuTracker wraps most description images in
/// `<var class="postImg" title="https://...">`. Browsers render them with a
/// script, but the sanitized description needs a real `<img>` element.
fn expand_post_images(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    let mut output = String::with_capacity(raw.len() + 64);
    let mut cursor = 0;

    while let Some(found) = lower[cursor..].find("<var") {
        let start = cursor + found;
        let Some(relative_end) = raw[start..].find('>') else {
            break;
        };
        let end = start + relative_end + 1;
        let tag = &raw[start..end];

        if lower[start..end].contains("postimg") {
            if let Some(title) = extract_attribute(tag, "title") {
                output.push_str(&raw[cursor..start]);
                output.push_str("<img src=\"");
                output.push_str(&escape_attribute(&title));
                output.push_str("\" alt=\"\" loading=\"lazy\">");
                cursor = end;
                continue;
            }
        }

        output.push_str(&raw[cursor..end]);
        cursor = end;
    }

    output.push_str(&raw[cursor..]);
    output
}

fn extract_attribute(tag: &str, wanted: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let mut index = 1;
    while index < bytes.len() {
        while index < bytes.len() && (bytes[index] as char).is_ascii_whitespace() {
            index += 1;
        }
        if index >= bytes.len() || bytes[index] == b'>' || bytes[index] == b'/' {
            break;
        }

        let name_start = index;
        while index < bytes.len()
            && !(bytes[index] as char).is_ascii_whitespace()
            && bytes[index] != b'='
            && bytes[index] != b'>'
            && bytes[index] != b'/'
        {
            index += 1;
        }
        let name = &tag[name_start..index];

        while index < bytes.len() && (bytes[index] as char).is_ascii_whitespace() {
            index += 1;
        }

        let mut value = None;
        if index < bytes.len() && bytes[index] == b'=' {
            index += 1;
            while index < bytes.len() && (bytes[index] as char).is_ascii_whitespace() {
                index += 1;
            }
            if index < bytes.len() {
                let quote = bytes[index];
                if quote == b'"' || quote == b'\'' {
                    index += 1;
                    let value_start = index;
                    while index < bytes.len() && bytes[index] != quote {
                        index += 1;
                    }
                    value = Some(tag[value_start..index].to_owned());
                    if index < bytes.len() {
                        index += 1;
                    }
                } else {
                    let value_start = index;
                    while index < bytes.len()
                        && !(bytes[index] as char).is_ascii_whitespace()
                        && bytes[index] != b'>'
                    {
                        index += 1;
                    }
                    value = Some(tag[value_start..index].to_owned());
                }
            }
        }

        if name.eq_ignore_ascii_case(wanted) {
            return value;
        }
    }

    None
}

fn escape_attribute(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn extract_media_info(body: Option<ElementRef<'_>>, description_text: &str) -> Option<String> {
    if let Some(body) = body {
        for element in body.select(&sel("pre, code")) {
            let text = element.text().collect::<String>();
            if text.contains("MediaInfo") || (text.contains("General") && text.contains("Format")) {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.chars().take(12_000).collect());
                }
            }
        }
    }

    let lower = description_text.to_lowercase();
    let index = lower.find("mediainfo")?;
    let tail = &description_text[index..];
    let value = tail.chars().take(6_000).collect::<String>();
    if value.trim().is_empty() {
        None
    } else {
        Some(value)
    }
}

fn is_interesting_image(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return false;
    }
    !lower.contains("/templates/")
        && !lower.contains("/smiles/")
        && !lower.contains("/smilies/")
        && !lower.contains("icon_minipost")
        && !lower.contains("spacer.gif")
}

fn rewrite_urls(html: &str, base: &Url) -> String {
    let mut result = html.to_owned();
    for attr in ["href", "src", "poster"] {
        result = rewrite_attribute(&result, attr, base);
    }
    result
}

fn rewrite_attribute(html: &str, attribute: &str, base: &Url) -> String {
    let lower = html.to_ascii_lowercase();
    let needle = format!(" {attribute}=");
    let mut cursor = 0;
    let mut output = String::with_capacity(html.len());
    let mut last = 0;

    while let Some(found) = lower[cursor..].find(&needle) {
        let start = cursor + found + needle.len();
        let mut value_start = start;
        let bytes = html.as_bytes();
        while value_start < bytes.len() && bytes[value_start].is_ascii_whitespace() {
            value_start += 1;
        }
        if value_start >= bytes.len() {
            break;
        }
        let quote = match bytes[value_start] {
            b'"' | b'\'' => {
                value_start += 1;
                Some(bytes[value_start - 1] as char)
            }
            _ => None,
        };
        let value_end = if let Some(quote) = quote {
            html[value_start..]
                .find(quote)
                .map(|offset| value_start + offset)
        } else {
            html[value_start..]
                .find(|c: char| c.is_ascii_whitespace() || c == '>')
                .map(|offset| value_start + offset)
        };
        let Some(value_end) = value_end else { break };
        let value = &html[value_start..value_end];
        let absolute = absolutize(base, value);
        if absolute != value {
            output.push_str(&html[last..value_start]);
            output.push_str(&absolute);
            last = value_end;
        }
        cursor = value_end.max(start);
    }

    if last == 0 {
        html.to_owned()
    } else {
        output.push_str(&html[last..]);
        output
    }
}

fn absolutize(base: &Url, value: &str) -> String {
    let value = value.trim();
    if value.is_empty()
        || value.starts_with('#')
        || value.starts_with("data:")
        || value.starts_with("mailto:")
        || value.starts_with("magnet:")
        || value.starts_with("javascript:")
        || value.starts_with("tel:")
    {
        return value.to_owned();
    }
    if let Some(rest) = value.strip_prefix("//") {
        return format!("{}://{rest}", base.scheme());
    }
    if let Ok(url) = Url::parse(value) {
        if !url.scheme().is_empty() {
            return value.to_owned();
        }
    }
    base.join(value)
        .map(|url| url.to_string())
        .unwrap_or_else(|_| value.to_owned())
}

pub fn absolute_url(forum_base: &Url, path: &str) -> String {
    forum_base
        .join(path)
        .map(|url| url.to_string())
        .unwrap_or_else(|_| path.to_owned())
}

fn pagination_pages(document: &Html, page_size: u32, current: u32, has_items: bool) -> Option<u32> {
    let mut max_start = 0u32;
    for link in document.select(&sel("a[href*=\"start=\"]")) {
        if let Some(href) = link.attr("href") {
            if let Some(start) = query_param_u64(href, "start") {
                max_start = max_start.max(start as u32);
            }
        }
    }
    if max_start > 0 {
        Some(max_start / page_size.max(1) + 1)
    } else if has_items {
        Some(current + 1)
    } else {
        None
    }
}

fn total_results(document: &Html) -> Option<u32> {
    let text = document.root_element().text().collect::<String>();
    for label in ["Результатов поиска:", "Результатов поиска", "Найдено:"]
    {
        if let Some(index) = text.find(label) {
            let tail = &text[index + label.len()..];
            let digits = tail
                .chars()
                .skip_while(|c| !c.is_ascii_digit())
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>();
            if let Ok(value) = digits.parse() {
                return Some(value);
            }
        }
    }
    None
}

fn number_after_label(text: &str, labels: &[&str]) -> Option<u32> {
    let lower = text.to_lowercase();
    for label in labels {
        let label = label.to_lowercase();
        if let Some(index) = lower.find(&label) {
            let tail = &text[index + label.len()..];
            let digits = tail
                .chars()
                .skip_while(|c| !c.is_ascii_digit())
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>();
            if let Ok(value) = digits.parse() {
                return Some(value);
            }
        }
    }
    None
}

fn format_timestamp(timestamp: i64) -> String {
    DateTime::from_timestamp(timestamp, 0)
        .map(|date| date.with_timezone(&Local).format("%d.%m.%Y").to_string())
        .unwrap_or_default()
}

fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.2} {}", UNITS[unit])
    }
}

fn normalize_ws(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn parse_u64(value: &str) -> Option<u64> {
    let digits = value
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect::<String>();
    if digits.is_empty() {
        None
    } else {
        digits.parse().ok()
    }
}

fn parse_u32(value: &str) -> Option<u32> {
    parse_u64(value).and_then(|value| u32::try_from(value).ok())
}

fn parse_i64(value: &str) -> Option<i64> {
    value.trim().parse().ok()
}

fn query_param_u64(href: &str, key: &str) -> Option<u64> {
    let (_, query) = href.split_once('?')?;
    for part in query.split('&') {
        let (name, value) = part.split_once('=').unwrap_or((part, ""));
        if name == key {
            return parse_u64(value);
        }
    }
    None
}
