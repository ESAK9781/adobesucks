use crate::types::*;
use lopdf::Document;

pub fn extract_form_fields(_doc: &Document) -> Vec<FormFieldInfo> {
    Vec::new()
}

pub fn set_field_value(_doc: &mut Document, _field_name: &str, _value: &str) -> PdfResult<()> {
    Err(PdfError::Other("Not yet implemented".into()))
}

pub fn set_checkbox(_doc: &mut Document, _field_name: &str, _checked: bool) -> PdfResult<()> {
    Err(PdfError::Other("Not yet implemented".into()))
}

pub fn add_form_field(_doc: &mut Document, _field: &FormFieldInfo) -> PdfResult<()> {
    Err(PdfError::Other("Not yet implemented".into()))
}
