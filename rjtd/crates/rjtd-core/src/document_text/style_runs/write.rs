use super::{DocumentTextStyleEvent, parser::parse_style_body};
use crate::document_text::write::Shift;
use crate::{Error, Result};

fn invalid() -> Error {
    Error::InvalidData("incomplete or inconsistent DocumentText style coverage".into())
}

pub(in crate::document_text) fn push_run(out: &mut Vec<u8>, count: usize) -> Result<()> {
    if count > 0 {
        out.push(0);
        out.extend(u32::try_from(count).map_err(|_| invalid())?.to_be_bytes());
    }
    Ok(())
}

// Runs encode source UTF-16 lengths. A property change consumes one unit
// itself, and its state then persists until superseded by another change.
pub(in crate::document_text) fn rewrite(
    tail: &[u8],
    old: usize,
    payload: &[u8],
    shifts: &[Shift],
) -> Result<Vec<u8>> {
    let new = payload.len() / 2;
    if old == 0 && new > 0 && tail.is_empty() {
        let mut out = Vec::new();
        push_run(&mut out, new)?;
        return Ok(out);
    }
    let same_lengths = shifts.iter().all(|s| s.old.len() == s.new.len());
    if tail.is_empty() || tail[0] == 0xff || shifts.is_empty() {
        return Ok(tail.to_vec());
    }
    let section = parse_style_body(
        tail,
        0,
        u32::try_from(old).map_err(|_| invalid())?,
        0,
        Vec::new(),
    );
    if section.truncated() || !section.terminal_bytes().is_empty() {
        return Err(invalid());
    }
    let mut out = Vec::new();
    let mut covered = 0;
    let mut next = 0;
    for event in section.events() {
        match event {
            DocumentTextStyleEvent::Run(run) => covered = run.source_span().unit_end(),
            DocumentTextStyleEvent::PropertyChange(change) => {
                let at = change.source_span().unit_start();
                covered = at + 1;
                // A change at the first unit also applies to an inserted prefix.
                // Interior insertions inherit the style on their left.
                let pos = if at == 0 {
                    0
                } else {
                    Shift::boundary(shifts, at)?
                };
                if pos < next || pos >= new {
                    return Err(Error::Unsupported("deleting a character style boundary"));
                }
                if !crate::document_text::write::is_boundary(payload, pos) {
                    return Err(Error::Unsupported(
                        "character property splits a surrogate pair",
                    ));
                }
                push_run(&mut out, pos - next)?;
                out.extend(change.raw_bytes());
                next = pos + 1;
            }
        }
    }
    if covered != old {
        return Err(invalid());
    }
    if same_lengths {
        return Ok(tail.to_vec());
    }
    push_run(&mut out, new - next)?;
    out.extend(section.trailing_bytes());
    Ok(out)
}

use super::DocumentTextStyleTypedValue as Value;
use std::collections::BTreeMap;

fn raw(value: Value) -> Vec<u8> {
    match value {
        Value::U8(v) => vec![v],
        Value::U16(v) => v.to_be_bytes().to_vec(),
        Value::U32(v) => v.to_be_bytes().to_vec(),
    }
}

pub(in crate::document_text) struct StyleChange {
    pub junction: bool,
    pub range: std::ops::Range<usize>,
    pub values: Vec<(u8, Value, Value)>,
}

pub(in crate::document_text) fn restyle(
    tail: &[u8],
    units: usize,
    changes: &[StyleChange],
) -> Result<Vec<u8>> {
    let mut events = BTreeMap::<usize, BTreeMap<u8, Vec<u8>>>::new();
    let mut changed = [false; 256];
    for change in changes {
        for &(id, _, _) in &change.values {
            changed[usize::from(id)] = true;
        }
    }
    let mut trailing = tail;
    if !tail.is_empty() && tail[0] != 0xff {
        let section = parse_style_body(
            tail,
            0,
            u32::try_from(units).map_err(|_| invalid())?,
            0,
            Vec::new(),
        );
        if section.truncated() || !section.terminal_bytes().is_empty() {
            return Err(invalid());
        }
        let mut covered = 0;
        for event in section.events() {
            match event {
                DocumentTextStyleEvent::Run(r) => covered = r.source_span().unit_end(),
                DocumentTextStyleEvent::PropertyChange(c) => {
                    let props = events.entry(c.source_span().unit_start()).or_default();
                    let mut last = 0;
                    for p in c.properties() {
                        let id = p.property_id();
                        if id <= last
                            || id == 255
                            || (changed[usize::from(id)] && p.typed_value().is_none())
                        {
                            return Err(Error::Unsupported("ambiguous character style property"));
                        }
                        props.insert(id, p.raw_value().to_vec());
                        last = id;
                    }
                    covered = c.source_span().unit_end();
                }
            }
        }
        if covered != units {
            return Err(invalid());
        }
        trailing = &tail[tail.len() - section.trailing_bytes().len()..];
    }
    for StyleChange {
        range,
        values,
        junction,
    } in changes
    {
        for &(id, value, default) in values {
            let restore = events
                .range(..=range.end)
                .rev()
                .find_map(|(_, properties)| properties.get(&id))
                .cloned()
                .unwrap_or_else(|| raw(default));
            if !junction && matches!(id, 4 | 5 | 13 | 20) {
                let supported = |v: &[u8]| match id {
                    4 | 5 => matches!(v, [0 | 50]),
                    13 => matches!(v, [0, 0 | 1]),
                    _ => <[u8; 4]>::try_from(v).is_ok_and(|v| {
                        crate::document_text::JtdFace::known_flags(u32::from_be_bytes(v))
                    }),
                };
                let current = events
                    .range(..=range.start)
                    .rev()
                    .find_map(|(_, p)| p.get(&id));
                if current.is_some_and(|v| !supported(v))
                    || events
                        .range(range.clone())
                        .any(|(_, p)| p.get(&id).is_some_and(|v| !supported(v)))
                {
                    return Err(Error::Unsupported("unrecognized face or script flags"));
                }
            }
            for (_, properties) in events.range_mut(range.clone()) {
                properties.remove(&id);
            }
            events
                .entry(range.start)
                .or_default()
                .insert(id, raw(value));
            if range.end < units {
                events.entry(range.end).or_default().insert(id, restore);
            }
        }
    }
    serialize(events, units, trailing)
}

type Changes = BTreeMap<usize, BTreeMap<u8, Vec<u8>>>;
fn serialize(events: Changes, units: usize, trailing: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut cursor = 0;
    for (at, properties) in events {
        if properties.is_empty() {
            continue;
        }
        push_run(&mut out, at - cursor)?;
        out.push(0xfe);
        for (id, bytes) in properties {
            out.extend([id, bytes.len() as u8]);
            out.extend(bytes);
        }
        out.extend([0xff, 0]);
        cursor = at + 1;
    }
    push_run(&mut out, units - cursor)?;
    out.extend(trailing);
    Ok(out)
}

// Removing a ruby wrapper can coalesce two property changes on the same
// following character. In that case the last value per property wins.
// Do not use this rule for literal replacements or unrecognized properties.
pub(in crate::document_text) fn rewrite_controls(
    tail: &[u8],
    old: usize,
    payload: &[u8],
    shifts: &[Shift],
) -> Result<Vec<u8>> {
    match rewrite(tail, old, payload, shifts) {
        Err(Error::Unsupported(_)) => {}
        result => return result,
    }
    let new = payload.len() / 2;
    let section = parse_style_body(
        tail,
        0,
        u32::try_from(old).map_err(|_| invalid())?,
        0,
        Vec::new(),
    );
    if section.truncated() || !section.terminal_bytes().is_empty() {
        return Err(invalid());
    }
    let mut events = Changes::new();
    let mut covered = 0;
    for e in section.events() {
        let DocumentTextStyleEvent::PropertyChange(c) = e else {
            if let DocumentTextStyleEvent::Run(r) = e {
                covered = r.source_span().unit_end();
            }
            continue;
        };
        let at = c.source_span().unit_start();
        covered = at + 1;
        let pos = match Shift::boundary(shifts, at) {
            Ok(i) => i,
            Err(_) => {
                let s = &shifts[shifts.partition_point(|s| s.old.end <= at)];
                if !s.new.is_empty() {
                    return Err(invalid());
                }
                s.new.start
            }
        };
        if pos > new || !crate::document_text::write::is_boundary(payload, pos) {
            return Err(invalid());
        }
        let mut previous = 0;
        for p in c.properties() {
            let id = p.property_id();
            if previous >= id || !matches!(id, 2..=5 | 13 | 15 | 20) || p.typed_value().is_none() {
                return Err(Error::Unsupported(
                    "unknown property inside removed control",
                ));
            }
            previous = id;
            if pos < new {
                events
                    .entry(pos)
                    .or_default()
                    .insert(id, p.raw_value().to_vec());
            }
        }
    }
    if covered != old {
        return Err(invalid());
    }
    serialize(events, new, section.trailing_bytes())
}
