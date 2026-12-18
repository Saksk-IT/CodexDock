//! Pelican test results. Parse the saved reply once when the result dialog opens.
mod renderer;

use crate::{
    model::{TestBatch, PELICAN_LABEL},
    paint::{Canvas, Rect},
};
use anyhow::{Context, Result};
use renderer::Renderer;
use std::path::Path;
use windows::Win32::Foundation::HWND;

#[derive(Default)]
pub struct Previews {
    // One-based action IDs, matching readResult and flagResult.
    pages: Vec<(usize, String)>,
    current: Option<usize>,
    renderer: Option<Renderer>,
}

impl Previews {
    pub fn for_batch(batch: &TestBatch) -> Self {
        if batch.label != PELICAN_LABEL {
            return Self::default();
        }
        let pages = batch
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, row)| {
                let text = row.outcome.as_ref()?.as_ref().ok()?;
                Some((i + 1, extract(text)?.to_owned()))
            })
            .collect();
        Self {
            pages,
            ..Self::default()
        }
    }

    pub fn first(&self) -> Option<usize> {
        self.pages.first().map(|p| p.0)
    }

    pub fn has(&self, row: usize) -> bool {
        self.pages.iter().any(|p| p.0 == row)
    }

    pub fn current(&self) -> Option<usize> {
        self.current.map(|i| self.pages[i].0)
    }

    pub fn neighbors(&self) -> Option<(usize, usize, usize, usize)> {
        let i = self.current?;
        let n = self.pages.len();
        (n > 1).then(|| {
            (
                self.pages[(i + n - 1) % n].0,
                self.pages[(i + 1) % n].0,
                i + 1,
                n,
            )
        })
    }

    pub fn select(&mut self, row: usize, owner: HWND, root: &Path) -> Result<()> {
        let i = self
            .pages
            .iter()
            .position(|p| p.0 == row)
            .context("未找到完整网页")?;
        if self.renderer.is_none() {
            self.renderer = Some(Renderer::start(owner, root)?);
        }
        self.renderer.as_ref().unwrap().load(&self.pages[i].1)?;
        self.current = Some(i);
        Ok(())
    }

    pub fn list(&mut self) {
        self.current = None;
        self.renderer = None;
    }

    pub fn place(&self, rect: Option<Rect>, canvas: &Canvas) {
        if let Some(view) = &self.renderer {
            view.place(rect, canvas);
        }
    }

    pub fn failed(&self) -> bool {
        self.renderer.as_ref().is_some_and(Renderer::failed)
    }
}

// Adapted from Cockpit Tools' codex_pelican.rs. Only render complete documents,
// never guesses made from a truncated code block or a partial HTML response.
fn extract(reply: &str) -> Option<&str> {
    let mut fence = None;
    let mut pos = 0;
    let mut fenced = false;
    for line in reply.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            if let Some((marker, start, eligible)) = fence {
                if trimmed == marker {
                    if eligible {
                        if let Some(doc) = document(&reply[start..pos]) {
                            return Some(doc);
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
        document(reply)
    }
}

fn document(text: &str) -> Option<&str> {
    let lower = text.to_ascii_lowercase();
    for (open, close) in [("<html", "</html>"), ("<svg", "</svg>")] {
        let Some((start, _)) = lower.match_indices(open).find(|(pos, _)| {
            lower
                .as_bytes()
                .get(pos + open.len())
                .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>')
        }) else {
            continue;
        };
        let end = lower.rfind(close).filter(|&end| end > start)?;
        let start = if open == "<html" {
            lower[..start].rfind("<!doctype html").unwrap_or(start)
        } else {
            start
        };
        return Some(&text[start..end + close.len()]);
    }
    None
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
