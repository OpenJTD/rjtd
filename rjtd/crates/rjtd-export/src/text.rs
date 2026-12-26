use rjtd_model::{Block, Document};

pub fn to_plain_text(document: &Document) -> String {
    document.plain_text()
}

pub fn to_markdown(document: &Document) -> String {
    let mut output = String::new();

    for block in document.blocks() {
        match block {
            Block::Paragraph(paragraph) => {
                output.extend(paragraph.visible_text_fragments());
                output.push_str("\n\n");
            }
            Block::Unknown(_) => {
                output.push_str("<!-- UnknownBlock preserved by rjtd -->\n\n");
            }
        }
    }

    output
}
