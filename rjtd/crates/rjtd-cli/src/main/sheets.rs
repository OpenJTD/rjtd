use rjtd_core::ParseLimits;
use rjtd_model::Document;

use crate::input::read_file;

use super::support::{escaped_text, required_path, write_stdout, write_stdout_line};

pub(crate) fn run_sheets(mut args: impl Iterator<Item = String>) -> Result<(), String> {
    let path = required_path(args.next(), "sheets")?;
    let selected = match args.next().as_deref() {
        None => None,
        Some("--text") => Some(
            args.next()
                .and_then(|index| index.parse::<usize>().ok())
                .ok_or("--text requires a nonnegative sheet inventory index")?,
        ),
        Some(argument) => return Err(format!("unexpected sheets argument: {argument}")),
    };
    if let Some(argument) = args.next() {
        return Err(format!("unexpected sheets argument: {argument}"));
    }

    let bytes = read_file(path)?;
    let document = Document::open_sheet_archive_with_limits(&bytes, ParseLimits::DEFAULT)
        .map_err(|error| error.to_string())?;
    let inventory = document
        .document_sheets()
        .map_err(|error| error.to_string())?;
    if let Some(index) = selected {
        let sheet = inventory
            .sheets
            .get(index)
            .ok_or_else(|| format!("sheet inventory index {index} is out of range"))?;
        return write_stdout(&sheet.plain_text().map_err(|error| error.to_string())?);
    }

    write_stdout_line(&format!("sheet-candidates\t{}", inventory.sheets.len()))?;
    for (index, sheet) in inventory.sheets.iter().enumerate() {
        let body = sheet.body();
        let path = body.path().ok_or("sheet body has no CFB path")?;
        let id = sheet
            .storage_id_candidate()
            .map_or_else(|| "-".into(), |id| id.to_string());
        let name = sheet
            .name_candidate()
            .map_or_else(|| "-".into(), escaped_text);
        write_stdout_line(&format!(
            "sheet\t{index}\tcontainer={}\tdirectory={}\tstorage-id-candidate={id}\t{}\t{name}",
            sheet.container_index(),
            body.id(),
            escaped_text(path),
        ))?;
    }
    for metadata in inventory.metadata_streams {
        write_stdout_line(&format!(
            "sheet-metadata\tcontainer={}\tdirectory={}\t{}",
            metadata.container_index,
            metadata.directory_id,
            escaped_text(&metadata.path),
        ))?;
    }
    Ok(())
}
