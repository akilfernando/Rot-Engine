//! A stop as text for another process on this computer, and back. The text
//! is JSON in which every number that JSON readers may round is itself text,
//! and it is cut into parts that fit a small message.
use super::*;
use serde::{Deserialize, Serialize};

/// The most bytes a part takes as a JSON string, with room beside it for the
/// rest of a 12 KiB message.
pub const PART_BYTES: usize = 11 * 1024;
/// The longest text [`read_stop`] takes. A stop at every limit is shorter.
pub const MAX_STOP_BYTES: usize = 1024 * 1024;

/// What an opaque value may be; the stop holds these as static text.
const KINDS: [&str; 5] = ["nonfinite", "function", "thread", "userdata", "opaque"];

#[derive(Serialize, Deserialize)]
struct Stop {
    #[serde(with = "text")]
    run: u64,
    #[serde(with = "text")]
    stop: u64,
    source_id: String,
    source_hash: String,
    binding_id: String,
    object_id: Option<String>,
    phase: Phase,
    #[serde(with = "text")]
    committed_tick: u64,
    #[serde(with = "text")]
    attempted_tick: u64,
    #[serde(with = "text")]
    commit_revision: u64,
    #[serde(with = "text")]
    attempted_commit_revision: u64,
    line: Option<u32>,
    reason: StopReason,
    frames: Vec<Frame>,
    nodes: Vec<Node>,
    truncated: bool,
    partial_tables: Vec<u32>,
    repeats: Vec<(u32, u32)>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Node {
    Nil,
    Boolean(bool),
    Integer(#[serde(with = "text")] i64),
    Number(#[serde(with = "text")] f64),
    Text(String),
    Object(String),
    /// Key and value nodes.
    Table(Vec<(u32, u32)>),
    Cycle,
    Opaque(String),
    Truncated,
}

/// A number as the text that reads back as exactly the same number.
mod text {
    use serde::{de::Error, Deserialize, Deserializer, Serializer};
    pub fn serialize<T: std::fmt::Display, S: Serializer>(
        value: &T,
        to: S,
    ) -> Result<S::Ok, S::Error> {
        to.collect_str(value)
    }
    pub fn deserialize<'de, T: std::str::FromStr, D: Deserializer<'de>>(
        from: D,
    ) -> Result<T, D::Error> {
        let text = String::deserialize(from)?;
        text.parse().map_err(|_| D::Error::custom("not a number"))
    }
}

/// The whole stop as text for [`read_stop`].
pub fn write_stop(stop: &StopSnapshot) -> String {
    // Named one by one, so a new field cannot be left out unnoticed.
    let StopSnapshot {
        run,
        stop,
        source_id,
        source_hash,
        binding_id,
        object_id,
        phase,
        committed_tick,
        attempted_tick,
        commit_revision,
        attempted_commit_revision,
        line,
        reason,
        frames,
        nodes,
        truncated,
        partial_tables,
        repeats,
    } = stop.clone();
    let nodes = nodes.into_iter().map(|node| match node {
        ValueNode::Nil => Node::Nil,
        ValueNode::Boolean(value) => Node::Boolean(value),
        ValueNode::Integer(value) => Node::Integer(value),
        ValueNode::Number(value) => Node::Number(value),
        ValueNode::Text(value) => Node::Text(value),
        ValueNode::Object(name) => Node::Object(name),
        ValueNode::Table(entries) => Node::Table(
            entries
                .into_iter()
                .map(|entry| (entry.key, entry.value))
                .collect(),
        ),
        ValueNode::Cycle => Node::Cycle,
        ValueNode::Opaque(kind) => Node::Opaque(kind.into()),
        ValueNode::Truncated => Node::Truncated,
    });
    let stop = Stop {
        run: run.0,
        stop: stop.0,
        source_id,
        source_hash,
        binding_id,
        object_id,
        phase,
        committed_tick,
        attempted_tick,
        commit_revision,
        attempted_commit_revision,
        line,
        reason,
        frames,
        nodes: nodes.collect(),
        truncated,
        partial_tables,
        repeats,
    };
    serde_json::to_string(&stop).expect("text, numbers and lists")
}

/// Read what [`write_stop`] wrote. It comes from another process, so every
/// node a reader may follow is checked to exist and to end.
pub fn read_stop(text: &str) -> Result<StopSnapshot, &'static str> {
    if text.len() > MAX_STOP_BYTES {
        return Err("the stop is too long");
    }
    let stop: Stop = serde_json::from_str(text).map_err(|_| "the stop cannot be read")?;
    if !stop.sound() {
        return Err("the stop's values do not fit together");
    }
    let nodes = stop.nodes.into_iter().map(|node| match node {
        Node::Nil => ValueNode::Nil,
        Node::Boolean(value) => ValueNode::Boolean(value),
        Node::Integer(value) => ValueNode::Integer(value),
        Node::Number(value) => ValueNode::Number(value),
        Node::Text(value) => ValueNode::Text(value),
        Node::Object(name) => ValueNode::Object(name),
        Node::Table(entries) => ValueNode::Table(
            entries
                .into_iter()
                .map(|(key, value)| TableEntry { key, value })
                .collect(),
        ),
        Node::Cycle => ValueNode::Cycle,
        Node::Opaque(kind) => ValueNode::Opaque(
            KINDS
                .into_iter()
                .find(|known| *known == kind)
                .unwrap_or("opaque"),
        ),
        Node::Truncated => ValueNode::Truncated,
    });
    Ok(StopSnapshot {
        run: DebugRunId(stop.run),
        stop: StopId(stop.stop),
        source_id: stop.source_id,
        source_hash: stop.source_hash,
        binding_id: stop.binding_id,
        object_id: stop.object_id,
        phase: stop.phase,
        committed_tick: stop.committed_tick,
        attempted_tick: stop.attempted_tick,
        commit_revision: stop.commit_revision,
        attempted_commit_revision: stop.attempted_commit_revision,
        line: stop.line,
        reason: stop.reason,
        nodes: nodes.collect(),
        frames: stop.frames,
        truncated: stop.truncated,
        partial_tables: stop.partial_tables,
        repeats: stop.repeats,
    })
}

impl Stop {
    /// Node 0 stands for what the limits cut. A table's entries come after
    /// it and a repeat points back, so following either always ends.
    fn sound(&self) -> bool {
        let count = self.nodes.len();
        let exists = |node: u32| (node as usize) < count;
        let after = |at: usize, node: u32| node == 0 || (node as usize > at && exists(node));
        matches!(self.nodes.first(), Some(Node::Truncated))
            && count <= MAX_NODES
            && self.frames.len() <= MAX_FRAMES
            && self
                .frames
                .iter()
                .flat_map(|frame| &frame.locals)
                .all(|local| exists(local.node))
            && self.nodes.iter().enumerate().all(|(at, node)| match node {
                Node::Table(entries) => entries
                    .iter()
                    .all(|(key, value)| after(at, *key) && after(at, *value)),
                Node::Number(value) => value.is_finite(),
                _ => true,
            })
            && self.partial_tables.iter().all(|table| exists(*table))
            && self
                .repeats
                .iter()
                .all(|(cycle, first)| first < cycle && exists(*cycle))
    }
}

/// Cut text into parts of at most [`PART_BYTES`] as JSON strings, in order;
/// joined again they are the text. There is always at least one.
pub fn parts(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut start, mut bytes) = (0, 2);
    for (at, char) in text.char_indices() {
        let size = match char {
            '"' | '\\' => 2,
            '\0'..='\x1f' => 6,
            _ => char.len_utf8(),
        };
        if bytes + size > PART_BYTES {
            parts.push(&text[start..at]);
            (start, bytes) = (at, 2);
        }
        bytes += size;
    }
    parts.push(&text[start..]);
    parts
}

#[cfg(test)]
mod tests {
    use super::super::tests::stop_in;
    use super::*;

    fn through(stop: &StopSnapshot) -> StopSnapshot {
        let text = write_stop(stop);
        let parts = parts(&text);
        for part in &parts {
            assert!(serde_json::to_string(part).unwrap().len() <= PART_BYTES);
        }
        read_stop(&parts.concat()).unwrap()
    }

    /// Everything a stop holds, floats to the last bit.
    fn assert_same(stop: &StopSnapshot) {
        assert_eq!(format!("{:?}", through(stop)), format!("{stop:?}"));
    }

    #[test]
    fn a_stop_reads_back_as_it_was() {
        let mut stop = stop_in(
            r#"
            local none, yes = nil, true
            local least, most = math.mininteger, math.maxinteger
            local third, tiny, zero, endless = 1/3, 5e-324, -0.0, 1/0
            local text = 'a "quoted" \\ line\n\0 ünï 語'
            local list = { 1, { deep = { deeper = {} } }, text }
            list.again = list
            local call, co = function() end, coroutine.create(function() end)
            local long = {}
            for i = 1, 40 do long[i] = i end
            capture()
            "#,
        );
        assert_same(&stop);
        stop.run = DebugRunId(u64::MAX);
        stop.stop = StopId(u64::MAX - 1);
        stop.object_id = Some("door".into());
        stop.line = Some(u32::MAX);
        stop.attempted_commit_revision = (1 << 53) + 1;
        for reason in [
            StopReason::Breakpoint,
            StopReason::Next,
            StopReason::StepInto,
            StopReason::StepOut,
        ] {
            stop.reason = reason;
            assert_same(&stop);
        }
        for kind in KINDS {
            stop.nodes.push(ValueNode::Opaque(kind));
        }
        stop.nodes.push(ValueNode::Object("Door".into()));
        assert_same(&stop);

        let back = through(&stop);
        let value = |path| match resolve_watch(&back, 0, path) {
            WatchValue::Value(node) => back.nodes[node as usize].clone(),
            other => panic!("{path}: {other:?}"),
        };
        assert!(matches!(value("least"), ValueNode::Integer(i64::MIN)));
        assert!(
            matches!(value("zero"), ValueNode::Number(n) if n.to_bits() == (-0.0f64).to_bits())
        );
        // Through the table shown again.
        assert!(matches!(value("list.again.1"), ValueNode::Integer(1)));
        assert_eq!(resolve_watch(&back, 0, "long.30"), WatchValue::PastLimits);
    }

    /// The values that take the most room: many nodes, and text of which
    /// every byte is escaped twice.
    #[test]
    fn a_stop_at_its_limits_goes_in_parts_and_back() {
        let stop = stop_in(
            r#"
            local wide = {}
            for i = 1, 16 do
                wide[i] = {}
                for j = 1, 16 do wide[i][j] = string.rep("\1", 200) .. i .. "," .. j end
            end
            local more = {}
            for i = 1, 16 do
                more[i] = {}
                for j = 1, 16 do more[i][j] = string.rep('"', 200) .. i .. "," .. j end
            end
            capture()
            "#,
        );
        assert!(stop.truncated, "the text limit is reached");
        let text = write_stop(&stop);
        assert!(text.len() > 10 * PART_BYTES, "{}", text.len());
        assert_same(&stop);
        // The most a stop can hold still reads back.
        let worst = MAX_STRINGS * 6 + MAX_NODES * 64 + (MAX_LOCALS + MAX_FRAMES) * 128;
        assert!(worst < MAX_STOP_BYTES);
    }

    #[test]
    fn parts_keep_characters_whole_and_empty_text_has_one() {
        assert_eq!(parts(""), [""]);
        for text in ["語".repeat(9000), "\"".repeat(30_000), "\0".repeat(5000)] {
            let cut = parts(&text);
            assert!(cut.len() > 1);
            assert_eq!(cut.concat(), text);
            for part in cut {
                assert!(serde_json::to_string(part).unwrap().len() <= PART_BYTES);
            }
        }
    }

    #[test]
    fn a_stop_that_does_not_fit_together_is_refused() {
        let stop = stop_in("local list = { { 1 } } list.again = list capture()");
        let refused = |change: &dyn Fn(&mut StopSnapshot)| {
            let mut stop = stop.clone();
            change(&mut stop);
            assert_eq!(
                read_stop(&write_stop(&stop)).unwrap_err(),
                "the stop's values do not fit together"
            );
        };
        refused(&|stop| stop.frames[0].locals[0].node = 9999);
        // A table inside itself would be drawn for ever.
        refused(&|stop| {
            let at = stop.frames[0].locals[0].node;
            stop.nodes[at as usize] = ValueNode::Table(vec![TableEntry { key: 0, value: at }]);
        });
        refused(&|stop| stop.repeats[0].1 = stop.repeats[0].0);
        refused(&|stop| stop.partial_tables.push(9999));
        refused(&|stop| stop.nodes.clear());
        refused(&|stop| stop.nodes.push(ValueNode::Number(f64::NAN)));
        assert!(read_stop("").is_err());
        assert!(read_stop(&write_stop(&stop)[1..]).is_err());
        assert!(read_stop(&" ".repeat(MAX_STOP_BYTES + 1)).is_err());
    }
}
