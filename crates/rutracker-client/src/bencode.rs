use std::collections::BTreeMap;

use crate::models::{TorrentFile, TorrentListing};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BValue {
    Int(i64),
    Bytes(Vec<u8>),
    List(Vec<BValue>),
    Dict(BTreeMap<Vec<u8>, BValue>),
}

#[derive(Debug, thiserror::Error)]
pub enum BencodeError {
    #[error("unexpected end of bencode data")]
    Eof,
    #[error("invalid bencode token at byte {0}")]
    Invalid(usize),
    #[error("bencode nesting is too deep")]
    TooDeep,
    #[error("bencode integer is invalid")]
    InvalidInteger,
    #[error("bencode string length is invalid")]
    InvalidLength,
    #[error("trailing data after bencode value")]
    TrailingData,
    #[error("torrent metadata is missing `info`")]
    MissingInfo,
    #[error("torrent metadata has an invalid file list")]
    InvalidFileList,
}

const MAX_DEPTH: usize = 64;

pub fn parse(bytes: &[u8]) -> Result<BValue, BencodeError> {
    let mut parser = Parser {
        data: bytes,
        pos: 0,
    };
    let value = parser.value(0)?;
    if parser.pos != bytes.len() {
        return Err(BencodeError::TrailingData);
    }
    Ok(value)
}

struct Parser<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn value(&mut self, depth: usize) -> Result<BValue, BencodeError> {
        if depth > MAX_DEPTH {
            return Err(BencodeError::TooDeep);
        }
        let token = *self.data.get(self.pos).ok_or(BencodeError::Eof)?;
        match token {
            b'i' => self.integer(),
            b'l' => {
                self.pos += 1;
                let mut values = Vec::new();
                while self.peek() != Some(b'e') {
                    values.push(self.value(depth + 1)?);
                }
                self.pos += 1;
                Ok(BValue::List(values))
            }
            b'd' => {
                self.pos += 1;
                let mut values = BTreeMap::new();
                while self.peek() != Some(b'e') {
                    let key = match self.value(depth + 1)? {
                        BValue::Bytes(bytes) => bytes,
                        _ => return Err(BencodeError::Invalid(self.pos)),
                    };
                    let value = self.value(depth + 1)?;
                    values.insert(key, value);
                }
                self.pos += 1;
                Ok(BValue::Dict(values))
            }
            b'0'..=b'9' => self.bytes(),
            _ => Err(BencodeError::Invalid(self.pos)),
        }
    }

    fn integer(&mut self) -> Result<BValue, BencodeError> {
        self.pos += 1;
        let start = self.pos;
        while let Some(token) = self.peek() {
            if token == b'e' {
                break;
            }
            self.pos += 1;
        }
        if self.peek() != Some(b'e') {
            return Err(BencodeError::Eof);
        }
        let raw = &self.data[start..self.pos];
        self.pos += 1;
        let text = std::str::from_utf8(raw).map_err(|_| BencodeError::InvalidInteger)?;
        let value = text
            .parse::<i64>()
            .map_err(|_| BencodeError::InvalidInteger)?;
        Ok(BValue::Int(value))
    }

    fn bytes(&mut self) -> Result<BValue, BencodeError> {
        let start = self.pos;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        if self.peek() != Some(b':') {
            return Err(BencodeError::InvalidLength);
        }
        let length_text = std::str::from_utf8(&self.data[start..self.pos])
            .map_err(|_| BencodeError::InvalidLength)?;
        let length: usize = length_text
            .parse()
            .map_err(|_| BencodeError::InvalidLength)?;
        self.pos += 1;
        let end = self
            .pos
            .checked_add(length)
            .ok_or(BencodeError::InvalidLength)?;
        if end > self.data.len() {
            return Err(BencodeError::Eof);
        }
        let bytes = self.data[self.pos..end].to_vec();
        self.pos = end;
        Ok(BValue::Bytes(bytes))
    }

    fn peek(&self) -> Option<u8> {
        self.data.get(self.pos).copied()
    }
}

pub fn torrent_listing(bytes: &[u8]) -> Result<TorrentListing, BencodeError> {
    let root = parse(bytes)?;
    let dict = match root {
        BValue::Dict(dict) => dict,
        _ => return Err(BencodeError::MissingInfo),
    };
    let info = match dict.get(b"info".as_slice()) {
        Some(BValue::Dict(info)) => info,
        _ => return Err(BencodeError::MissingInfo),
    };

    let name = info
        .get(b"name.utf-8".as_slice())
        .or_else(|| info.get(b"name".as_slice()))
        .and_then(bytes_to_string)
        .unwrap_or_else(|| "torrent".into());

    let mut files = Vec::new();
    if let Some(BValue::List(entries)) = info.get(b"files".as_slice()) {
        for entry in entries {
            let BValue::Dict(entry) = entry else {
                return Err(BencodeError::InvalidFileList);
            };
            let length = match entry.get(b"length".as_slice()) {
                Some(BValue::Int(length)) if *length >= 0 => *length as u64,
                _ => return Err(BencodeError::InvalidFileList),
            };
            let path = match entry
                .get(b"path.utf-8".as_slice())
                .or_else(|| entry.get(b"path".as_slice()))
            {
                Some(BValue::List(parts)) => parts
                    .iter()
                    .filter_map(|part| match part {
                        BValue::Bytes(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("/"),
                _ => return Err(BencodeError::InvalidFileList),
            };
            if path.is_empty() {
                return Err(BencodeError::InvalidFileList);
            }
            files.push(TorrentFile { path, length });
        }
    } else if let Some(BValue::Int(length)) = info.get(b"length".as_slice()) {
        if *length < 0 {
            return Err(BencodeError::InvalidFileList);
        }
        files.push(TorrentFile {
            path: name.clone(),
            length: *length as u64,
        });
    } else {
        return Err(BencodeError::InvalidFileList);
    }

    files.sort_by(|a, b| a.path.cmp(&b.path));
    let total_size = files.iter().map(|file| file.length).sum();
    Ok(TorrentListing {
        name,
        total_size,
        files,
    })
}

fn bytes_to_string(value: &BValue) -> Option<String> {
    match value {
        BValue::Bytes(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn simple_torrent() -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(b"d4:infod4:name5:album6:lengthi1234e5:filesl");
        data.extend_from_slice(b"d6:lengthi10e4:pathl5:a.txtee");
        data.extend_from_slice(b"d6:lengthi20e4:pathl3:sub6:b.flacee");
        data.extend_from_slice(b"eee");
        data
    }

    #[test]
    fn parses_integers_strings_lists_dicts() {
        let value = parse(b"d3:foo3:bar4:listli1ei2eee").unwrap();
        let BValue::Dict(dict) = value else {
            panic!("dict expected");
        };
        assert_eq!(
            dict.get(b"foo".as_slice()),
            Some(&BValue::Bytes(b"bar".to_vec()))
        );
        assert_eq!(
            dict.get(b"list".as_slice()),
            Some(&BValue::List(vec![BValue::Int(1), BValue::Int(2)]))
        );
    }

    #[test]
    fn extracts_torrent_file_list() {
        let listing = torrent_listing(&simple_torrent()).unwrap();
        assert_eq!(listing.name, "album");
        assert_eq!(listing.files.len(), 2);
        assert_eq!(listing.files[0].path, "a.txt");
        assert_eq!(listing.files[1].path, "sub/b.flac");
        assert_eq!(listing.total_size, 30);
    }

    #[test]
    fn rejects_broken_bencode() {
        assert!(parse(b"d4:info").is_err());
        assert!(parse(b"i12").is_err());
        assert!(parse(b"5:abc").is_err());
    }
}
