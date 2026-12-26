use rjtd_core::container::read_cfb_stream;

use rjtd_core::layout_mark::line_mark::{LineMarkDeltas, LineMarkInterval};

pub(super) struct LineMarkSignal {
    pub(super) signature: String,
    pub(super) len: String,
    pub(super) declared_count: String,
    pub(super) parsed_records: String,
    pub(super) deltas: String,
    pub(super) records: Vec<LineMarkInterval>,
}

pub(super) fn line_mark_signal(bytes: &[u8]) -> LineMarkSignal {
    let Ok(stream) = read_cfb_stream(bytes, "/LineMark") else {
        return LineMarkSignal::missing();
    };
    let view = LineMarkDeltas::new(&stream);
    let declared_count = view.declared_count().unwrap_or_default();
    let records = view.intervals().collect::<Vec<_>>();
    let parsed_records = records.len();
    let delta_signature = records
        .iter()
        .map(|record| {
            format!(
                "{}:0x{:04x}:{}-{}",
                record.delta(),
                record.flag_word,
                record.unit_start,
                record.unit_end
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    LineMarkSignal {
        signature: format!(
            "len={},declared={},parsed={},deltas={}",
            stream.len(),
            declared_count,
            parsed_records,
            delta_signature
        ),
        len: stream.len().to_string(),
        declared_count: declared_count.to_string(),
        parsed_records: parsed_records.to_string(),
        deltas: delta_signature,
        records,
    }
}

impl LineMarkSignal {
    fn missing() -> Self {
        Self {
            signature: "missing".to_string(),
            len: "missing".to_string(),
            declared_count: "missing".to_string(),
            parsed_records: "missing".to_string(),
            deltas: "missing".to_string(),
            records: Vec::new(),
        }
    }
}
