use crate::{BindingError, Context, StatusCode, XmlConfiguration};
use quick_xml::{Reader, events::Event};
use serde::{
    Deserialize,
    de::{self, MapAccess, Visitor},
};
use serde_json::{Map, Value, map::Entry};

pub(crate) fn supports(media: &str) -> bool {
    matches!(media, "application/xml" | "text/xml")
        || (media.starts_with("application/vnd") && media.ends_with("+xml"))
}
fn invalid() -> BindingError {
    BindingError::field("$", "invalid_xml")
}
pub(crate) fn body(ctx: &Context<'_>) -> Result<Value, BindingError> {
    let config = ctx
        .environment()
        .get::<XmlConfiguration>()
        .cloned()
        .unwrap_or_default();
    if ctx.body().len() > config.max_body_bytes {
        let mut error = BindingError::field("$", "body_limit");
        error.status = StatusCode::PAYLOAD_TOO_LARGE;
        return Err(error);
    }
    let text = std::str::from_utf8(ctx.body()).map_err(|_| invalid())?;
    if text.trim().is_empty() {
        return Err(BindingError::field("$", "empty_body"));
    }
    if !text.chars().all(xml_char) {
        return Err(invalid());
    }
    scan(text, config.max_depth)?;
    quick_xml::de::from_str::<XmlValue>(text)
        .map(|v| v.0)
        .map_err(|_| invalid())
}
fn xml_char(ch: char) -> bool {
    matches!(ch, '\t' | '\n' | '\r') || (ch >= '\u{20}' && ch != '\u{fffe}' && ch != '\u{ffff}')
}
struct Safety {
    depth: usize,
    roots: usize,
    limit: usize,
}
impl Safety {
    fn begin(&mut self, empty: bool) -> Result<(), BindingError> {
        if self.depth == 0 {
            self.roots += 1;
            if self.roots > 1 {
                return Err(invalid());
            }
        }
        if self.depth + 1 > self.limit {
            return Err(BindingError::field("$", "depth_limit"));
        }
        if !empty {
            self.depth += 1;
        }
        Ok(())
    }
    fn outside(&self, bytes: &[u8]) -> Result<(), BindingError> {
        if self.depth == 0 && !bytes.iter().all(u8::is_ascii_whitespace) {
            Err(invalid())
        } else {
            Ok(())
        }
    }
    fn reference(&self, event: quick_xml::events::BytesRef<'_>) -> Result<(), BindingError> {
        if self.depth == 0 {
            return Err(invalid());
        }
        if let Some(ch) = event.resolve_char_ref().map_err(|_| invalid())? {
            if xml_char(ch) {
                return Ok(());
            }
            return Err(invalid());
        }
        if matches!(event.as_ref(), "amp" | "lt" | "gt" | "apos" | "quot") {
            Ok(())
        } else {
            Err(BindingError::field("$", "unsafe_xml_entity"))
        }
    }
}
fn scan(text: &str, limit: usize) -> Result<(), BindingError> {
    let mut reader = Reader::from_str(text);
    let mut safety = Safety {
        depth: 0,
        roots: 0,
        limit,
    };
    loop {
        match reader.read_event().map_err(|_| invalid())? {
            Event::Start(_) => safety.begin(false)?,
            Event::Empty(_) => safety.begin(true)?,
            Event::End(_) => {
                safety.depth = safety.depth.checked_sub(1).ok_or_else(invalid)?;
            }
            Event::DocType(_) => return Err(BindingError::field("$", "unsafe_xml_dtd")),
            Event::GeneralRef(reference) => safety.reference(reference)?,
            Event::Text(text) => safety.outside(text.as_ref().as_bytes())?,
            Event::CData(text) => safety.outside(text.as_ref().as_bytes())?,
            Event::Decl(decl) => {
                if let Some(encoding) = decl.encoding()
                    && !encoding
                        .map_err(|_| invalid())?
                        .eq_ignore_ascii_case("utf-8")
                {
                    return Err(BindingError::field("$", "unsupported_charset"));
                }
                if decl.version().map_err(|_| invalid())?.as_ref() != "1.0" {
                    return Err(invalid());
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if safety.depth != 0 || safety.roots != 1 {
        return Err(invalid());
    }
    Ok(())
}
struct XmlValue(Value);
impl<'de> Deserialize<'de> for XmlValue {
    fn deserialize<D: de::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(XmlVisitor).map(Self)
    }
}
struct XmlVisitor;
impl<'de> Visitor<'de> for XmlVisitor {
    type Value = Value;
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("XML model data")
    }
    fn visit_str<E: de::Error>(self, value: &str) -> Result<Value, E> {
        Ok(Value::String(value.into()))
    }
    fn visit_string<E: de::Error>(self, value: String) -> Result<Value, E> {
        Ok(Value::String(value))
    }
    fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::String(String::new()))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut values = Map::new();
        while let Some((key, value)) = map.next_entry::<String, XmlValue>()? {
            if key == "@xmlns" || key.starts_with("@xmlns:") {
                continue;
            }
            match values.entry(key) {
                Entry::Vacant(entry) => {
                    entry.insert(value.0);
                }
                Entry::Occupied(mut entry) => {
                    let old = entry.get_mut();
                    if let Value::Array(items) = old {
                        items.push(value.0);
                    } else {
                        *old = Value::Array(vec![old.take(), value.0]);
                    }
                }
            }
        }
        if values.len() == 1 && values.contains_key("$text") {
            return Ok(values.remove("$text").unwrap());
        }
        Ok(Value::Object(values))
    }
}
