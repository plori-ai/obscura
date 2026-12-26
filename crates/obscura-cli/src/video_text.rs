use std::collections::HashMap;
use std::time::Duration;

use obscura_browser::Page;
use serde::Deserialize;
use serde_json::{json, Value};

const SCRIPT: &str = concat!(include_str!("video_text.js"), "(false)");
const FRAME_SCRIPT: &str = concat!(include_str!("video_text.js"), "(true)");
const STEP_S: f64 = 0.5;
const MAX_SAMPLES: u64 = 40;
const MAX_WARNINGS: usize = 12;
/// Pages with thousands of text elements take seconds for each frame.
pub const BUDGET: Duration = Duration::from_secs(10);

/// One problem of one line of text in one frame.
#[derive(Deserialize)]
struct Problem {
    /// The same problem has the same key in every frame.
    key: String,
    /// Problems of one group share one warning.
    group: String,
    rank: f64,
    px: f64,
    /// Position of the text relative to the box or the text of the problem.
    at: [f64; 2],
    text: String,
    message: String,
}

struct Held {
    worst: Problem,
    from: f64,
    until: f64,
}

/// Text layout problems that two neighbouring samples both show. Text that moves
/// or fades between scenes shows a problem in one sample, or at another place.
#[derive(Default)]
pub struct TextLayout {
    seconds: f64,
    last: HashMap<String, (f64, [f64; 2])>,
    held: HashMap<String, Held>,
    unread: Option<f64>,
}

/// Evenly spaced frames, with the first and the last one.
pub fn sample_frames(total: u64, fps: f64) -> impl Iterator<Item = u64> {
    let count = ((total as f64 / fps / STEP_S).round() as u64 + 1).clamp(2, MAX_SAMPLES);
    (0..count).map(move |i| i * (total - 1) / (count - 1))
}

impl TextLayout {
    pub fn observe(&mut self, seconds: f64, page: &mut Page) {
        let problems = serde_json::from_value::<Vec<Problem>>(page.evaluate_host(SCRIPT)).unwrap_or_else(|_| {
            self.stop(seconds);
            Vec::new()
        });
        let mut now = HashMap::new();
        for problem in problems {
            let steady = self.last.get(&problem.key).is_some_and(|(px, at)| {
                (px - problem.px).abs() <= (0.25 * problem.px).clamp(2.0, 10.0)
                    && at.iter().zip(&problem.at).all(|(a, b)| (a - b).abs() <= 10.0)
            });
            now.insert(problem.key.clone(), (problem.px, problem.at));
            if !steady { continue; }
            match self.held.get_mut(&problem.key) {
                Some(held) => {
                    held.until = seconds;
                    if problem.px > held.worst.px { held.worst = problem; }
                }
                None => {
                    self.held.insert(problem.key.clone(), Held { worst: problem, from: self.seconds, until: seconds });
                }
            }
        }
        self.last = now;
        self.seconds = seconds;
    }

    /// Records that the text was not checked from `seconds` on.
    pub fn stop(&mut self, seconds: f64) {
        self.unread.get_or_insert(seconds);
    }

    /// The most serious problems first.
    pub fn warnings(self) -> Vec<Value> {
        let warning = |message: String, seconds: f64| {
            json!({"code": "text_layout", "message": message, "time": (seconds * 100.0).round() / 100.0})
        };
        let mut held: Vec<Held> = self.held.into_values().collect();
        held.sort_by(|a, b| b.worst.rank.total_cmp(&a.worst.rank)
            .then(a.from.total_cmp(&b.from)).then_with(|| a.worst.key.cmp(&b.worst.key)));
        let mut groups: Vec<Vec<Held>> = Vec::new();
        for problem in held {
            match groups.iter_mut().find(|group| group[0].worst.group == problem.worst.group) {
                Some(group) => group.push(problem),
                None => groups.push(vec![problem]),
            }
        }
        let mut warnings: Vec<Value> = groups.iter().map(|group| {
            let first = &group[0];
            let mut message = format!("{} Seen from {:.1} s to {:.1} s.", first.worst.message, first.from, first.until);
            let mut others: Vec<&str> = Vec::new();
            for Held { worst, .. } in &group[1..] {
                if worst.text != first.worst.text && !others.contains(&worst.text.as_str()) { others.push(&worst.text); }
            }
            if !others.is_empty() {
                message += &format!(" Same for {}", others[..others.len().min(3)].join(", "));
                if others.len() > 3 { message += &format!(" and {} more", others.len() - 3); }
                message.push('.');
            }
            warning(message, first.from)
        }).collect();
        if let Some(seconds) = self.unread {
            warnings.insert(0, warning("The text layout was not checked from this time on.".into(), seconds));
        }
        warnings.truncate(MAX_WARNINGS);
        warnings
    }
}

// The detailed check reports individual runs, including a single bad frame.
// Only the two preceding positions and a bounded list of warnings survive a seek.
#[derive(Deserialize)]
struct Position {
    element: String,
    text: String,
    at: [f64; 2],
    size: f64,
    #[serde(skip)]
    held: bool,
}

impl Position {
    fn distance(&self, other: &Self) -> f64 {
        (self.at[0] - other.at[0]).hypot(self.at[1] - other.at[1])
    }
}

#[derive(Deserialize)]
struct Issue {
    rule: String,
    at: [f64; 2],
    element: String,
    text: String,
    message: String,
}

struct Run {
    first: u64,
    last: u64,
    issue: Issue,
    held: bool,
}

impl Run {
    // A line that keeps moving through an edge or behind a box is a transition.
    // Preserve brief incidents and problems that come to rest.
    fn moving(&self) -> bool {
        self.last - self.first >= 2 && !self.held
            && matches!(self.issue.rule.as_str(), "frame" | "cut" | "cover")
    }
}

type Positions = std::collections::BTreeMap<String, Position>;

#[derive(Deserialize)]
struct Frame {
    issues: Vec<Issue>,
    positions: Positions,
}

#[derive(Default)]
pub struct FrameCheck {
    previous: Positions,
    last: Positions,
    runs: Vec<Run>,
    checked: u64,
    truncated: bool,
}

impl FrameCheck {
    fn record(&mut self, index: u64, issue: Issue) {
        if let Some(run) = self.runs.iter_mut().find(|r| {
            r.last + 1 >= index && r.issue.rule == issue.rule
                && r.issue.element == issue.element && r.issue.text == issue.text
        }) {
            run.held |= run.issue.at.iter().zip(issue.at).all(|(a, b)| (a - b).abs() <= 2.0);
            run.issue.at = issue.at;
            run.last = index;
        } else if self.runs.len() < MAX_WARNINGS {
            self.runs.push(Run { first: index, last: index, issue, held: false });
        } else {
            self.truncated = true;
        }
    }

    pub fn observe(&mut self, index: u64, page: &mut Page) -> bool {
        let Ok(mut frame) = serde_json::from_value::<Frame>(page.evaluate_host(FRAME_SCRIPT)) else {
            return false;
        };
        for (key, after) in &mut frame.positions {
            let Some(mid) = self.last.get(key) else { continue };
            after.held = mid.distance(after) <= 2.0;
            let Some(before) = self.previous.get(key) else { continue };
            // A one-frame excursion, or a step between two holds. A smooth
            // move has neither. Missing or replaced captions break the track.
            let travel = before.distance(mid);
            let returned = before.distance(after) <= (mid.size * 0.2).max(2.0);
            if travel >= mid.size.max(12.0) && (returned || (before.held && after.held)) {
                self.record(index - 1, Issue {
                    rule: "jump".into(), at: mid.at, element: mid.element.clone(), text: mid.text.clone(),
                    message: format!("{} ({}) jumps {:.0} px between adjacent frames.", mid.text, mid.element, travel),
                });
            }
        }
        for issue in frame.issues { self.record(index, issue); }
        self.previous = std::mem::replace(&mut self.last, frame.positions);
        self.checked += 1;
        true
    }

    pub fn finish(self, fields: &mut Value, fps: f64) {
        fields["text_check"] = json!({
            "frames": self.checked, "truncated": self.truncated,
            "scope": "HTML and SVG text only. No text inside canvas, 3D scenes, images or video."
        });
        let mut warnings: Vec<_> = self.runs.into_iter().filter(|r| !r.moving()).map(|run| json!({
            "code": "text_layout", "rule": run.issue.rule, "element": run.issue.element,
            "frame": run.first, "last_frame": run.last, "time": run.first as f64 / fps,
            "message": run.issue.message,
        })).collect();
        if fields["frames"].as_u64() != Some(self.checked) {
            warnings.push(json!({"code": "text_layout", "time": self.checked as f64 / fps,
                "message": "The text layout was not checked from this time on."}));
        }
        fields["warnings"] = warnings.into();
    }
}
