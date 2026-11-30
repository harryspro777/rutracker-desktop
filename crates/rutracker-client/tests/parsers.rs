use encoding_rs::WINDOWS_1251;
use rutracker_client::decode::decode_page;
use rutracker_client::models::{SearchQuery, SortField, SortOrder};
use rutracker_client::parse::{parse_categories, parse_login_page, parse_search, parse_topic};
use url::Url;

fn fixture(name: &str) -> String {
    let html = match name {
        "search" => include_str!("fixtures/search.html"),
        "topic" => include_str!("fixtures/topic.html"),
        "login" => include_str!("fixtures/login.html"),
        _ => panic!("unknown fixture"),
    };
    let (bytes, _, _) = WINDOWS_1251.encode(html);
    let page = decode_page(
        bytes.as_ref(),
        Some("text/html; charset=windows-1251"),
        WINDOWS_1251,
    );
    assert!(
        !page.had_errors,
        "fixture should be representable in cp1251"
    );
    page.text
}

fn forum_base() -> Url {
    Url::parse("https://rutracker.org/forum/").unwrap()
}

#[test]
fn search_page_is_parsed_from_cp1251() {
    let query = SearchQuery {
        query: "фильм".into(),
        only_seeded: false,
        min_seeds: 0,
        sort: SortField::Seeds,
        order: SortOrder::Desc,
        ..SearchQuery::default()
    };
    let page = parse_search(&fixture("search"), &forum_base(), &query);

    assert_eq!(page.items.len(), 2);
    assert_eq!(page.total_results, Some(42));
    assert_eq!(page.total_pages, Some(3));
    assert_eq!(page.page_size, 50);

    let first = &page.items[0];
    assert_eq!(first.id, 100);
    assert_eq!(
        first.title,
        "(Фантастика) Фильм & приключения (2024) WEB-DL 1080p"
    );
    assert_eq!(first.category, "Зарубежное кино");
    assert_eq!(first.forum_id, Some(7));
    assert_eq!(first.author, "Кинолюб");
    assert_eq!(first.size_bytes, 1_501_158_688);
    assert_eq!(first.size_human, "1.40 GB");
    assert_eq!(first.seeds, 12);
    assert_eq!(first.leeches, 3);
    assert_eq!(first.downloads, 321);
    assert_eq!(first.status, "Проверено");
    assert_eq!(
        first.topic_url,
        "https://rutracker.org/forum/viewtopic.php?t=100"
    );
    assert_eq!(
        first.download_url,
        "https://rutracker.org/forum/dl.php?t=100"
    );
    assert_eq!(first.registered_ts, Some(1_700_000_000));
    assert_eq!(first.registered, "15.11.2023");
}

#[test]
fn seeded_filter_is_applied_after_parsing() {
    let query = SearchQuery {
        only_seeded: true,
        min_seeds: 2,
        ..SearchQuery::default()
    };
    let page = parse_search(&fixture("search"), &forum_base(), &query);
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].id, 100);
}

#[test]
fn categories_are_grouped_and_indented() {
    let categories = parse_categories(&fixture("search"));
    assert_eq!(categories.len(), 3);
    let movie = categories.iter().find(|item| item.id == "7").unwrap();
    assert_eq!(movie.group, "Кино, Видео и ТВ");
    assert!(movie.has_subforums);
    assert_eq!(movie.depth, 0);
    let game = categories.iter().find(|item| item.id == "5").unwrap();
    assert_eq!(game.group, "Игры");
}

#[test]
fn topic_page_is_parsed_and_sanitized() {
    let topic = parse_topic(&fixture("topic"), &forum_base(), 100, 0);

    assert_eq!(
        topic.title,
        "(Фантастика) Фильм & приключения (2024) WEB-DL 1080p"
    );
    assert_eq!(topic.category, "Зарубежное кино");
    assert_eq!(topic.forum_id, Some(7));
    assert_eq!(topic.author, "Кинолюб");
    assert_eq!(topic.size_bytes, 1_501_158_688);
    assert_eq!(topic.size_human, "1.4 GB");
    assert_eq!(topic.seeds, 5);
    assert_eq!(topic.leeches, 2);
    assert_eq!(topic.downloads, 828);
    assert_eq!(topic.registered, "03-окт-24 12:00");
    assert_eq!(
        topic.hash.as_deref(),
        Some("0123456789ABCDEF0123456789ABCDEF01234567")
    );
    assert!(topic
        .magnet
        .as_deref()
        .unwrap()
        .starts_with("magnet:?xt=urn:btih:"));
    assert_eq!(
        topic.torrent_url,
        "https://rutracker.org/forum/dl.php?t=100"
    );

    assert!(topic.description_html.contains("Тестовое описание"));
    assert!(topic
        .description_html
        .contains("https://rutracker.org/forum/viewtopic.php?t=200"));
    assert!(topic
        .description_html
        .contains("https://static.t-ru.org/posters/poster.jpg"));
    assert!(topic
        .description_html
        .contains("https://i129.fastpic.org/big/2024/0101/poster-var.jpg"));
    assert!(!topic.description_html.contains("<var"));
    assert!(!topic.description_html.contains("<script"));
    assert!(!topic.description_html.contains("javascript:"));
    assert_eq!(topic.images.len(), 3);
    assert_eq!(
        topic.poster.as_deref(),
        Some("https://i129.fastpic.org/big/2024/0101/poster-var.jpg")
    );
    assert!(topic
        .media_info
        .as_deref()
        .unwrap()
        .contains("Format : Matroska"));

    assert_eq!(topic.comments.len(), 1);
    let comment = &topic.comments[0];
    assert_eq!(comment.author, "Зритель");
    assert_eq!(comment.date, "04-окт-24 13:30");
    assert!(!comment.body_html.contains("<script"));
    assert!(!comment.body_html.contains("javascript:"));
    assert_eq!(
        comment.post_url.as_deref(),
        Some("https://rutracker.org/forum/viewtopic.php?p=2#2")
    );
    assert_eq!(topic.comments_pages, Some(2));
}

#[test]
fn login_page_exposes_captcha_and_hidden_fields() {
    let page = parse_login_page(&fixture("login"), &forum_base());
    assert_eq!(page.action, "https://rutracker.org/forum/login.php");
    assert_eq!(
        page.hidden.get("redirect").map(String::as_str),
        Some("index.php")
    );
    assert_eq!(
        page.hidden.get("cap_sid").map(String::as_str),
        Some("abc123")
    );
    assert_eq!(
        page.captcha_image.as_deref(),
        Some("https://rutracker.org/forum/cap_code.php?sid=abc123")
    );
}
