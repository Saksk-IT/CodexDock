//! Pelican test results. Parse the saved reply once when the result dialog opens.
mod renderer;

use crate::{
    model::{TestBatch, PELICAN_LABEL},
    paint::{Canvas, Rect},
};
use anyhow::{Context, Result};
use codexdock_core::preview::extract;
use renderer::Renderer;
use std::path::Path;
use windows::Win32::Foundation::HWND;

#[derive(Default)]
pub struct Previews {
    // One-based action IDs, matching readResult and flagResult.
    pages: Vec<(usize, String)>,
    current: Option<usize>,
    renderer: Option<Renderer>,
    // In the comparison sheet at most two isolated documents are live.
    pair: Vec<(usize, Renderer)>,
    pub comparison: Option<usize>,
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
        self.comparison = None;
        self.pair.clear();
    }

    pub fn compare(&mut self, batch: &TestBatch, first: usize, owner: HWND, root: &Path) {
        self.list();
        self.comparison = Some(first);
        for (i, row) in batch.rows.iter().enumerate().skip(first).take(2) {
            if let Some(Ok(reply)) = &row.outcome {
                if let Some(source) = extract(reply) {
                    if let Ok(view) = Renderer::start(owner, root) {
                        if view.load(source).is_ok() {
                            self.pair.push((i + 1, view));
                        }
                    }
                }
            }
        }
    }

    pub fn place_pair(&self, k: usize, rect: Rect, c: &Canvas) -> bool {
        if let Some((_, view)) = self.pair.iter().find(|(id, _)| *id == k) {
            view.place(Some(rect), c);
            return true;
        }
        false
    }

    pub fn place(&self, rect: Option<Rect>, canvas: &Canvas) {
        if rect.is_none() {
            for (_, view) in &self.pair {
                view.place(None, canvas);
            }
        }
        if let Some(view) = &self.renderer {
            view.place(rect, canvas);
        }
    }

    #[cfg(test)]
    pub fn print_review_pair(&self, dest: &mut [u8], width: usize) -> Result<()> {
        anyhow::ensure!(self.pair.len() == 2, "预期两个预览控件");
        for (_, renderer) in &self.pair {
            renderer.print_review(dest, width)?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn pair_presented(&self) -> bool {
        self.pair.len() == 2 && self.pair.iter().all(|(_, view)| view.presented())
    }

    pub fn failed(&self) -> bool {
        self.renderer.as_ref().is_some_and(Renderer::failed)
            || self.pair.iter().any(|(_, view)| view.failed())
    }
}
