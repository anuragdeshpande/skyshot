//! The words read in a selection (by each system's own text recognition), put in reading order,
//! so that the overlay can show them and let some be picked with the mouse, as in a document.

/// A word and where it stands, in pixels from the top-left corner of the picture it was read in.
#[derive(Clone, Debug)]
pub struct Word {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub text: String,
}

/// Words in reading order: line after line, left to right.
pub struct Words {
    pub list: Vec<Word>,
    /// The line each word is on, and that line's height.
    line: Vec<(usize, f32)>,
}

impl Words {
    /// Puts words into lines by where they stand. (A reader's own lines are not kept: it cuts a
    /// line in two at a wide gap or at a row of dashes.)
    pub fn arrange(mut raw: Vec<Word>) -> Words {
        raw.retain(|w| !w.text.trim().is_empty() && w.w > 0.0 && w.h > 0.0);
        raw.sort_by(|a, b| (a.y + a.h / 2.0).total_cmp(&(b.y + b.h / 2.0)));
        // (a line: its middle, its height, its words)
        let mut rows: Vec<(f32, f32, Vec<Word>)> = Vec::new();
        for w in raw {
            let mid = w.y + w.h / 2.0;
            match rows.last_mut() {
                Some((m, rh, row)) if (mid - *m).abs() < rh.max(w.h) * 0.5 => {
                    // (a dash is low and thin: the line keeps the height of its tallest word)
                    if w.h > *rh {
                        (*m, *rh) = (mid, w.h);
                    }
                    row.push(w);
                }
                _ => rows.push((mid, w.h, vec![w])),
            }
        }
        let (mut list, mut line) = (Vec::new(), Vec::new());
        for (i, (_, h, mut row)) in rows.into_iter().enumerate() {
            row.sort_by(|a, b| a.x.total_cmp(&b.x));
            for w in row {
                list.push(w);
                line.push((i, h));
            }
        }
        Words { list, line }
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The words from `a` to `b` (in either order) as text: a space between words, a new line
    /// between lines.
    pub fn text(&self, a: usize, b: usize) -> String {
        let (a, b) = (a.min(b), a.max(b).min(self.list.len().saturating_sub(1)));
        let mut out = String::new();
        for i in a..=b {
            let Some(w) = self.list.get(i) else { break };
            if i > a {
                let p = &self.list[i - 1];
                if self.line[i].0 != self.line[i - 1].0 {
                    out.push('\n');
                } else {
                    // Dashes the reader took apart ("-" "-release") go back together when
                    // they touch.
                    let touching = w.x - (p.x + p.w) < self.line[i].1 * 0.32 && (p.text.ends_with('-') || w.text.starts_with('-'));
                    if !touching {
                        out.push(' ');
                    }
                }
            }
            out.push_str(w.text.trim());
        }
        out
    }

    /// Everything, as text.
    pub fn all(&self) -> String {
        if self.list.is_empty() {
            String::new()
        } else {
            self.text(0, self.list.len() - 1)
        }
    }

    /// Whether any word meets the rectangle from (l, t) to (r, b) (with a little room around
    /// each word): what a drag from one corner to the other went over.
    pub fn meets(&self, l: f32, t: f32, r: f32, b: f32, room: f32) -> bool {
        self.list.iter().any(|w| l < w.x + w.w + room && r >= w.x - room && t < w.y + w.h + room && b >= w.y - room)
    }

    /// The word nearest to a point: on the line nearest to it, the word nearest along the line.
    pub fn nearest(&self, x: f32, y: f32) -> Option<usize> {
        let dy = |w: &Word| if y < w.y { w.y - y } else if y > w.y + w.h { y - (w.y + w.h) } else { 0.0 };
        let dx = |w: &Word| if x < w.x { w.x - x } else if x > w.x + w.w { x - (w.x + w.w) } else { 0.0 };
        let on = self.list.iter().enumerate().min_by(|a, b| dy(a.1).total_cmp(&dy(b.1))).map(|(i, _)| self.line[i].0)?;
        self.list.iter().enumerate().filter(|(i, _)| self.line[*i].0 == on).min_by(|a, b| dx(a.1).total_cmp(&dx(b.1))).map(|(i, _)| i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(x: f32, y: f32, wd: f32, t: &str) -> Word {
        Word { x, y, w: wd, h: 20.0, text: t.into() }
    }

    #[test]
    fn lines_and_ranges() {
        // two lines, given out of order; the second has dashes taken apart
        let words = Words::arrange(vec![
            w(100.0, 50.0, 30.0, "build"),
            w(10.0, 10.0, 60.0, "Meeting"),
            w(80.0, 12.0, 50.0, "moved"),
            w(10.0, 50.0, 60.0, "cargo"),
            w(150.0, 58.0, 8.0, "-"),
            w(160.0, 50.0, 70.0, "-release"),
        ]);
        assert_eq!(words.all(), "Meeting moved\ncargo build --release");
        assert_eq!(words.text(1, 2), "moved\ncargo");
        assert_eq!(words.text(3, 3), "build");
        // (a drag over the first line meets it; one in the room between the lines, or below
        // everything, meets nothing)
        assert!(words.meets(0.0, 15.0, 500.0, 16.0, 2.0));
        assert!(words.meets(85.0, 0.0, 86.0, 100.0, 0.0));
        assert!(!words.meets(75.0, 0.0, 76.0, 100.0, 0.0));
        assert!(!words.meets(0.0, 34.0, 500.0, 46.0, 2.0));
        assert!(!words.meets(0.0, 100.0, 500.0, 300.0, 2.0));
        // far to the right of the first line: its last word; below everything: the last line
        assert_eq!(words.nearest(500.0, 15.0), Some(1));
        assert_eq!(words.nearest(0.0, 400.0), Some(2));
    }
}
