use scraper::{Html, Selector};
fn main() {
    let html =
        std::fs::read_to_string("crates/rutracker-client/tests/fixtures/topic.html").unwrap();
    let doc = Html::parse_document(&html);
    for sel in [
        "tbody[id^=post_]",
        "[id^=post_]",
        "tr",
        "td.poster_info",
        "div.post_body",
        ".post_body",
    ] {
        let selector = Selector::parse(sel).unwrap();
        println!("{sel}: {}", doc.select(&selector).count());
    }
    for body in doc.select(&Selector::parse(".post_body").unwrap()) {
        println!(
            "BODY id={:?} parent={:?} ancestors={:?}",
            body.value().id(),
            body.parent()
                .and_then(|p| p.value().as_element())
                .map(|e| e.name().to_string()),
            body.ancestors()
                .filter_map(|a| a
                    .value()
                    .as_element()
                    .map(|e| (e.name().to_string(), e.id().map(str::to_string))))
                .take(5)
                .collect::<Vec<_>>()
        );
    }
}
