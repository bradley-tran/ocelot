//! Reads what servers say on connections where only they can talk. Scripts know these as
//! `EventSource`.

use crate::net::MAX_BODY;

/// What has arrived of the current message.
#[derive(Default)]
pub struct Stream {
    /// The line that has not ended yet.
    line: Vec<u8>,
    /// Whether the last line has ended with a carriage return. A line feed then belongs to it.
    was_return: bool,
    has_started: bool,
    kind: String,
    data: String,
    /// What the server has called its last message, so that it can go on from there next time.
    id: String,
    has_new_id: bool,
}

#[derive(PartialEq, Debug)]
pub enum Item {
    Event {
        kind: String,
        data: String,
        id: String,
    },
    /// A name for the current place without a message.
    Id(String),
    /// How many milliseconds to wait before connecting again.
    Retry(u32),
}

impl Stream {
    /// A new connection after one that ended at the given place.
    pub fn after(id: String) -> Self {
        Self {
            id,
            ..Self::default()
        }
    }

    pub fn read(&mut self, bytes: &[u8]) -> Vec<Item> {
        let mut items = Vec::new();
        for &byte in bytes {
            let was_return = std::mem::replace(&mut self.was_return, byte == b'\r');
            match byte {
                b'\n' if was_return => {}
                b'\n' | b'\r' => {
                    let line = std::mem::take(&mut self.line);
                    items.extend(self.end_line(&line));
                }
                _ => self.line.push(byte),
            }
        }
        items
    }

    /// Whether the server never comes to the end of a message.
    pub fn is_too_long(&self) -> bool {
        self.line.len() + self.data.len() > MAX_BODY
    }

    fn end_line(&mut self, line: &[u8]) -> Option<Item> {
        let is_first = !std::mem::replace(&mut self.has_started, true);
        let mark = "\u{feff}".as_bytes();
        let line = line.strip_prefix(mark).filter(|_| is_first).unwrap_or(line);
        if line.is_empty() {
            return self.end_message();
        }
        let line = String::from_utf8_lossy(line);
        let (name, value) = line.split_once(':').unwrap_or((&line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match name {
            "event" => value.clone_into(&mut self.kind),
            "data" => {
                self.data.push_str(value);
                self.data.push('\n');
            }
            "id" if !value.contains('\0') => {
                self.has_new_id |= self.id != value;
                value.clone_into(&mut self.id);
            }
            "retry" if value.bytes().all(|byte| byte.is_ascii_digit()) => {
                return value.parse().ok().map(Item::Retry);
            }
            // Lines without a name are remarks, which servers use to keep the connection busy.
            _ => {}
        }
        None
    }

    fn end_message(&mut self) -> Option<Item> {
        let kind = std::mem::take(&mut self.kind);
        let mut data = std::mem::take(&mut self.data);
        let has_new_id = std::mem::take(&mut self.has_new_id);
        let id = self.id.clone();
        if data.pop().is_some() {
            Some(Item::Event { kind, data, id })
        } else {
            has_new_id.then_some(Item::Id(id))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(kind: &str, data: &str, id: &str) -> Item {
        let [kind, data, id] = [kind, data, id].map(str::to_owned);
        Item::Event { kind, data, id }
    }

    #[test]
    fn messages_are_read_as_the_standard_says() {
        let text = "\u{feff}: remark\n\ndata: one\ndata:two\ndata\n\nevent: add\rdata:  73857293\r\r\
                    id: 1\r\nretry: 500\r\nretry: 5s\r\nretry:\r\nother: x\r\ndata\r\n\r\n\
                    event: gone\nid: 2\n\ndata: \u{e9}\nid: a\0b\n\nid\ndata:x:y\n\ndata: unfinished";
        let expected = [
            event("", "one\ntwo\n", ""),
            event("add", " 73857293", ""),
            Item::Retry(500),
            event("", "", "1"),
            Item::Id("2".into()),
            event("", "\u{e9}", "2"),
            event("", "x:y", ""),
        ];
        assert_eq!(Stream::default().read(text.as_bytes()), expected);
        // It makes no difference how it is cut into pieces.
        for size in 1..8 {
            let mut stream = Stream::default();
            let parts = text.as_bytes().chunks(size);
            let items: Vec<_> = parts.flat_map(|part| stream.read(part)).collect();
            assert_eq!(items, expected, "{size}");
        }
    }

    #[test]
    fn the_place_is_kept_for_the_next_connection() {
        let mut stream = Stream::after("7".into());
        assert_eq!(stream.read(b"data: x\n\nid: 7\n\n"), [event("", "x", "7")]);
        assert_eq!(
            stream.read(b"data: \xff\xc3\n\n"),
            [event("", "\u{fffd}\u{fffd}", "7")]
        );
    }

    #[test]
    fn endless_messages_are_noticed() {
        let mut stream = Stream::default();
        let part = vec![b'x'; MAX_BODY / 2];
        stream.read(&part);
        stream.read(b"\ndata:");
        assert!(!stream.is_too_long());
        stream.read(&part);
        stream.read(b"\n");
        assert!(!stream.is_too_long());
        stream.read(b"data:");
        stream.read(&part);
        assert!(stream.is_too_long());
    }
}
