use super::*;
use crate::{DocumentTextFieldKind as Kind, JtdField, JtdFieldEdit};
use rjtd_core::document_text::rewrite_field_caches;

impl Document {
    /// Bind selected literals to safe web links, page-number fields.
    /// Replacements and removals require the old label and argument.
    pub fn prepare_original_fields(
        &self,
        edits: &[JtdFieldEdit<'_>],
        limit: usize,
    ) -> Result<Vec<u8>> {
        let before = self.text_field_candidates();
        let invalid = || Error::Unsupported("unsupported JTD field or label");
        if edits.len() > 4096 {
            return Err(invalid());
        }
        for edit in edits {
            if edit.previous.is_some()
                && !before.iter().any(|f| {
                    f.value_span().unit_start() == edit.unit_start
                        && f.cached_value() == edit.expected
                })
            {
                return Err(invalid());
            }
        }
        let copy = self.rewrite_original(limit, &[], |data, _| {
            rewrite_field_caches(data, edits, limit)
        })?;
        let next = parse_document(&copy)?;
        let after = next.text_field_candidates();
        let removed = edits.iter().filter(|e| e.previous.is_some()).count();
        if after.len() + removed
            != before.len() + edits.iter().filter(|e| e.field.is_some()).count()
        {
            return Err(invalid());
        }
        let mut old = before.iter().peekable();
        let mut new = after.iter();
        let unchanged = |a: &crate::DocumentTextFieldCandidate,
                         b: &crate::DocumentTextFieldCandidate| {
            a.kind() == b.kind()
                && a.cached_value() == b.cached_value()
                && a.argument() == b.argument()
        };
        for edit in edits {
            while let Some(f) = old.next_if(|f| f.value_span().unit_start() < edit.unit_start) {
                if !unchanged(f, new.next().ok_or_else(invalid)?) {
                    return Err(invalid());
                }
            }
            if edit.previous.is_some() {
                old.next().ok_or_else(invalid)?;
            }
            if let Some(field) = edit.field {
                let f = new.next().ok_or_else(invalid)?;
                if f.cached_value() != edit.expected
                    || !match field {
                        JtdField::Hyperlink(target) => {
                            f.kind() == Kind::Hyperlink && f.argument() == target
                        }
                        JtdField::PageNumber => f.kind() == Kind::PageNumber,
                    }
                {
                    return Err(invalid());
                }
            }
        }
        if old.len() != new.len() || !old.zip(new).all(|(a, b)| unchanged(a, b)) {
            return Err(invalid());
        }
        Ok(copy)
    }
}
