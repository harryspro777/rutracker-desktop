//! RuTracker HTTP client, cp1251 decoder, HTML parsers and torrent helpers.
//!
//! The client keeps no application state of its own beyond the cookie jar and a
//! short-lived pending login used for captcha challenges.

pub mod bencode;
pub mod client;
pub mod decode;
pub mod models;
pub mod parse;
pub mod torrent_client;

pub use client::{
    fallback_categories, ClientConfig, ClientError, PageTransport, RtClient, TransportRequest,
    TransportResponse, DEFAULT_USER_AGENT,
};
pub use decode::{decode_cp1251, decode_page, encode_cp1251_form};
pub use models::*;
