//! Extract drawing source only. The WebView2 and WebKit hosts enforce
//! their own navigation, network and script restrictions.
//! Adapted from Cockpit Tools' codex_pelican.rs. See NOTICE.md.

#[derive(Debug, PartialEq)]
pub struct Drawing<'a> {
    pub source: &'a str,
    pub html: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Complete,
    Embedded,
}

/// Accept only complete documents inside supported, closed Markdown fences.
pub fn extract(reply: &str) -> Option<&str> {
    let mut fence = None;
    let mut pos = 0;
    let mut fenced = false;
    for line in reply.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            if let Some((marker, start, eligible)) = fence {
                if trimmed == marker {
                    if eligible {
                        if let Some(doc) = document(&reply[start..pos], Format::Complete) {
                            return Some(doc.source);
                        }
                    }
                    fence = None;
                }
            } else {
                fenced = true;
                let marker = &trimmed[..trimmed
                    .bytes()
                    .take_while(|&b| b == trimmed.as_bytes()[0])
                    .count()];
                let lang = trimmed[marker.len()..].trim().to_ascii_lowercase();
                fence = Some((
                    marker,
                    pos + line.len(),
                    matches!(lang.as_str(), "html" | "svg" | "xml" | ""),
                ));
            }
        }
        pos += line.len();
    }
    if fenced {
        None
    } else {
        document(reply, Format::Complete).map(|d| d.source)
    }
}

/// The embedded viewer also accepts fenced HTML fragments and body-only pages.
pub fn embedded(text: &str) -> Option<Drawing<'_>> {
    document(text, Format::Embedded)
}

fn document(text: &str, format: Format) -> Option<Drawing<'_>> {
    // ASCII folding preserves byte offsets in the original UTF-8, including CJK.
    let lower = text.to_ascii_lowercase();
    let fragment = format == Format::Embedded;
    let boundary = |rest: &str| {
        rest.starts_with('>')
            || rest.starts_with(|c: char| {
                if fragment {
                    c.is_whitespace()
                } else {
                    c.is_ascii_whitespace()
                }
            })
    };
    let open = |tag: &str| {
        lower
            .match_indices(tag)
            .find_map(|(i, _)| boundary(&lower[i + tag.len()..]).then_some(i))
    };
    let mut html = open("<html");
    if fragment {
        if let Some(start) = lower.match_indices("```html").find_map(|(i, marker)| {
            let end = i + marker.len();
            lower[end..].starts_with(char::is_whitespace).then_some(end)
        }) {
            if let Some(end) = text[start..].find("```") {
                return Some(Drawing {
                    source: text[start..start + end].trim(),
                    html: true,
                });
            }
        }
        let doctype = lower.match_indices("<!doctype").find_map(|(i, prefix)| {
            let rest = &lower[i + prefix.len()..];
            let name = rest.trim_start();
            (rest.len() > name.len() && name.strip_prefix("html").is_some_and(boundary))
                .then_some(i)
        });
        html = [html, open("<body"), doctype].into_iter().flatten().min();
    }
    if let Some(start) = html {
        let end = lower.rfind("</html>").or_else(|| {
            if fragment {
                lower.rfind("</body>")
            } else {
                None
            }
        });
        if let Some(end) = end.filter(|&end| end > start) {
            let start = if fragment {
                start
            } else {
                lower[..start].rfind("<!doctype html").unwrap_or(start)
            };
            return Some(Drawing {
                source: &text[start..end + "</html>".len()],
                html: true,
            });
        }
        if !fragment {
            return None;
        }
    }
    let start = open("<svg")?;
    let end = if fragment {
        let tail = &lower[start + 4..];
        start + 4 + tail.find("</svg>")?
    } else {
        lower.rfind("</svg>").filter(|&end| end > start)?
    };
    Some(Drawing {
        source: &text[start..end + "</svg>".len()],
        html: false,
    })
}

#[test]
fn fragments_keep_native_compatibility_and_utf8_offsets() {
    for (reply, source, html) in [
        ("图形🐦 <BODY>好</body> 后", "<BODY>好</body>", true),
        (
            "说明\n```HTML\r\n <div>图</div> \r\n```",
            "<div>图</div>",
            true,
        ),
        ("介绍 <svg></svg> <svg></svg>", "<svg></svg>", false),
        (
            "<!doctype\nhtml>内容</html>",
            "<!doctype\nhtml>内容</html>",
            true,
        ),
    ] {
        assert_eq!(embedded(reply), Some(Drawing { source, html }));
    }
    assert!(embedded("<svgx></svg>").is_none());
    assert!(embedded("<html>未完成").is_none());
    assert!(extract("<body>图</body>").is_none());
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_documents_only() {
        let html = "<!DOCTYPE html>\r\n<HTML lang='zh'><body>鹈鹕</body></HTML>";
        let reply =
            format!("请将以下代码保存为 pelican.html。\r\n\r\n```html\r\n{html}\r\n```\r\n说明");
        assert_eq!(extract(&reply), Some(html));
        assert_eq!(extract(&format!("前言{html}后记")), Some(html));
        assert_eq!(
            extract("~~~svg\n<svg width='20'></svg>\n~~~"),
            Some("<svg width='20'></svg>")
        );
        assert_eq!(
            extract("```js\nfoo\n```\n```\n<svg></svg>\n```"),
            Some("<svg></svg>")
        );
        for partial in [
            "plain",
            "<svgx></svg>",
            "<html><svg></svg>",
            "```html\n<html></html>",
            "<html>未完成",
        ] {
            assert!(extract(partial).is_none());
        }
    }
}
