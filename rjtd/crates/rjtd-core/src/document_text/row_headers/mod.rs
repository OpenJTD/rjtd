mod parser;
mod types;

pub use parser::{map_document_text_with_row_headers, parse_document_text_row_headers};
pub use types::{
    DocumentTextRowHeaderFixedFields, DocumentTextRowHeaderPair,
    DocumentTextRowHeaderPairClassification, DocumentTextRowHeaderRecord,
};
