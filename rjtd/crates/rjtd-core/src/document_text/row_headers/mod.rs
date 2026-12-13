mod parser;
mod types;

pub use parser::parse_document_text_row_headers;
pub(super) use parser::row_header_record_end;
pub use types::{
    DocumentTextRowHeaderFixedFields, DocumentTextRowHeaderPair,
    DocumentTextRowHeaderPairClassification, DocumentTextRowHeaderRecord,
};
