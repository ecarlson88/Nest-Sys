//! Just enough XML for what Sonos sends: the text of an element found by
//! its local name (any `prefix:`), an attribute of a tag, and entities.
//! Everything here comes from the network: nothing is trusted to be well
//! formed, and nothing panics on what is not.

/// The longest entity looked at (`&#x10FFFF;`).
const ENTITY_MAX: usize = 10;

/// Text with XML's entities decoded; what is not one is left as it is.
pub fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let near = &rest.as_bytes()[..rest.len().min(ENTITY_MAX + 2)];
        let decoded = near.iter().position(|&b| b == b';').and_then(|end| {
            let c = match &rest[1..end] {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                e => e
                    .strip_prefix('#')
                    .and_then(|n| match n.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok(),
                        None => n.parse().ok(),
                    })
                    .and_then(char::from_u32),
            };
            c.map(|c| (c, end))
        });
        match decoded {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Text made safe inside an element or an attribute.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// Where the next opening tag named `name` (with any prefix) starts at or
/// after `from`, and where that tag ends (just past its `>`).
fn open_tag(xml: &str, name: &str, from: usize) -> Option<(usize, usize)> {
    let bytes = xml.as_bytes();
    let mut i = from;
    while let Some(off) = xml.get(i..)?.find('<') {
        let start = i + off;
        let after = start + 1;
        // The tag's name runs to whitespace, '/' or '>'.
        let name_end =
            xml[after..].find(|c: char| c.is_whitespace() || c == '/' || c == '>').map_or(xml.len(), |n| after + n);
        let full = &xml[after..name_end];
        let local = full.rsplit_once(':').map_or(full, |(_, l)| l);
        if local == name && !full.starts_with('/') && !full.starts_with('?') && !full.starts_with('!') {
            let end = xml[name_end..].find('>').map(|n| name_end + n + 1)?;
            return Some((start, end));
        }
        i = after;
        if i >= bytes.len() {
            break;
        }
    }
    None
}

/// Where the closing tag of `name` (with any prefix) after `from` starts,
/// and where it ends.
fn close_tag(xml: &str, name: &str, from: usize) -> Option<(usize, usize)> {
    let mut i = from;
    while let Some(off) = xml.get(i..)?.find("</") {
        let start = i + off;
        let end = xml[start..].find('>').map(|n| start + n + 1)?;
        let full = xml[start + 2..end - 1].trim();
        let local = full.rsplit_once(':').map_or(full, |(_, l)| l);
        if local == name {
            return Some((start, end));
        }
        i = start + 2;
    }
    None
}

/// The raw (undecoded) inside of every element named `name`, in order,
/// with each element's opening tag. A self-closing one has an empty inside.
/// Elements of the same name inside one another are not supported (Sonos
/// sends none of those it is used for).
pub fn elements<'a>(xml: &'a str, name: &str) -> Vec<(&'a str, &'a str)> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some((start, end)) = open_tag(xml, name, at) {
        let tag = &xml[start..end];
        if tag.ends_with("/>") {
            out.push((tag, ""));
            at = end;
            continue;
        }
        match close_tag(xml, name, end) {
            Some((cstart, cend)) => {
                out.push((tag, &xml[end..cstart]));
                at = cend;
            }
            None => break,
        }
    }
    out
}

/// The decoded text of the first element named `name`, if any.
pub fn text(xml: &str, name: &str) -> Option<String> {
    elements(xml, name).first().map(|(_, inner)| decode(inner.trim()))
}

/// The decoded value of `name="..."` (or `'...'`) in an opening tag.
pub fn attr(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag;
    while let Some(at) = rest.find(name) {
        let before_ok = at > 0 && rest.as_bytes()[at - 1].is_ascii_whitespace();
        let after = rest[at + name.len()..].trim_start();
        if before_ok {
            if let Some(value) = after.strip_prefix('=') {
                let value = value.trim_start();
                let quote = value.chars().next()?;
                if quote == '"' || quote == '\'' {
                    let inner = &value[1..];
                    let end = inner.find(quote)?;
                    return Some(decode(&inner[..end]));
                }
            }
        }
        rest = &rest[at + name.len()..];
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_entities() {
        assert_eq!(decode("a &amp; b &lt;c&gt; &quot;&apos;"), "a & b <c> \"'");
        assert_eq!(decode("&#233;&#xE9;"), "éé");
        assert_eq!(decode("&bogus; & &#xZZ; &"), "&bogus; & &#xZZ; &");
        assert_eq!(decode("&#x110000;"), "&#x110000;");
    }

    #[test]
    fn escapes_and_back() {
        let s = "Tom & \"Jerry\" <3 'em";
        assert_eq!(decode(&escape(s)), s);
    }

    #[test]
    fn finds_text_with_any_prefix() {
        let xml = r#"<DIDL-Lite><item id="1"><dc:title>Song &amp; Dance</dc:title><upnp:album>A</upnp:album></item></DIDL-Lite>"#;
        assert_eq!(text(xml, "title").as_deref(), Some("Song & Dance"));
        assert_eq!(text(xml, "album").as_deref(), Some("A"));
        assert_eq!(text(xml, "creator"), None);
    }

    #[test]
    fn a_prefix_of_another_name_is_not_it() {
        let xml =
            "<ZoneGroups><ZoneGroup Coordinator=\"A\"><x/></ZoneGroup><ZoneGroup Coordinator=\"B\"/></ZoneGroups>";
        let groups = elements(xml, "ZoneGroup");
        assert_eq!(groups.len(), 2);
        assert_eq!(attr(groups[0].0, "Coordinator").as_deref(), Some("A"));
        assert_eq!(groups[0].1, "<x/>");
        assert_eq!(attr(groups[1].0, "Coordinator").as_deref(), Some("B"));
    }

    #[test]
    fn attributes_need_a_whole_name() {
        let tag = r#"<ZoneGroupMember UUID="RINCON_1" ZoneName="Kitchen &amp; Bar" Name='x'>"#;
        assert_eq!(attr(tag, "ZoneName").as_deref(), Some("Kitchen & Bar"));
        assert_eq!(attr(tag, "Name").as_deref(), Some("x"));
        assert_eq!(attr(tag, "UUID").as_deref(), Some("RINCON_1"));
        assert_eq!(attr(tag, "Missing"), None);
    }

    #[test]
    fn rubbish_is_nothing_not_a_panic() {
        for xml in ["", "<", "<a", "<a>", "</a>", "<a><b>", "<<<>>>", "<a b=\"></a>", "<é>x</é>"] {
            let _ = text(xml, "a");
            let _ = elements(xml, "a");
            let _ = attr(xml, "b");
        }
        assert_eq!(text("<a>x", "a"), None, "never closed");
    }
}
