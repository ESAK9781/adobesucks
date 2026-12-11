use crate::cms_builder;
use crate::{
    PdfSigner, SignError, SignResult, SignatureAppearance, SignatureInspection, SignatureStatus,
};
use chrono::Utc;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, StringFormat};
use std::collections::{HashMap, HashSet};

/// Reserved size in raw bytes for the CMS/PKCS#7 DER blob (8192 bytes = 16384 hex chars).
const CONTENTS_PLACEHOLDER_BYTES: usize = 8192;

/// Unique placeholder ByteRange values so we can reliably locate and patch in-place
/// without shifting any byte offsets or colliding with pre-existing signatures.
const BR_SENTINEL_1: i64 = 1_111_111_111;
const BR_SENTINEL_2: i64 = 2_222_222_222;
const BR_SENTINEL_3: i64 = 3_333_333_333;

/// Inspect all signature fields (`/FT /Sig`) in a PDF byte buffer.
pub fn inspect_signatures(pdf_bytes: &[u8]) -> SignResult<Vec<SignatureInspection>> {
    let doc = Document::load_mem(pdf_bytes)
        .map_err(|e| SignError::Pdf(format!("Failed to parse PDF: {e}")))?;

    // Build a map from Widget ObjectId -> (page_index, rect) by walking all pages' /Annots
    let mut widget_locations: HashMap<ObjectId, (usize, [f32; 4])> = HashMap::new();
    let mut page_sig_widgets: Vec<(ObjectId, usize, [f32; 4])> = Vec::new();

    let pages = doc.get_pages();
    for (page_idx, (_page_num, &page_id)) in pages.iter().enumerate() {
        let Ok(page_dict) = doc.get_dictionary(page_id) else {
            continue;
        };
        let Ok(annots_obj) = page_dict.get(b"Annots") else {
            continue;
        };
        let Some(annots_arr) = resolve_array(&doc, annots_obj) else {
            continue;
        };
        for annot_ref in annots_arr {
            if let Ok(annot_id) = annot_ref.as_reference()
                && let Ok(annot_dict) = doc.get_dictionary(annot_id) {
                    let rect = extract_rect(&doc, annot_dict).unwrap_or([0.0; 4]);
                    widget_locations.insert(annot_id, (page_idx, rect));
                    if is_sig_field(&doc, annot_dict) {
                        page_sig_widgets.push((annot_id, page_idx, rect));
                    }
                }
        }
    }

    // Check /Root /Perms /DocMDP reference if present
    let doc_mdp_sig_id = find_root_doc_mdp_id(&doc);

    let mut seen_ids: HashSet<ObjectId> = HashSet::new();
    let mut results: Vec<SignatureInspection> = Vec::new();

    // 1. Walk /Root /AcroForm /Fields recursively
    if let Ok(catalog) = doc.catalog()
        && let Ok(acroform_obj) = catalog.get(b"AcroForm")
            && let Some(acroform_dict) = resolve_dict(&doc, acroform_obj)
                && let Ok(fields_obj) = acroform_dict.get(b"Fields")
                    && let Some(fields_arr) = resolve_array(&doc, fields_obj) {
                        for field_ref in fields_arr {
                            if let Ok(field_id) = field_ref.as_reference() {
                                collect_sig_fields_recursive(
                                    &doc,
                                    pdf_bytes,
                                    field_id,
                                    "",
                                    None,
                                    &widget_locations,
                                    doc_mdp_sig_id,
                                    &mut seen_ids,
                                    &mut results,
                                );
                            }
                        }
                    }

    // 2. Also include any /FT /Sig widgets found on pages that weren't in /AcroForm /Fields
    for (widget_id, page_idx, rect) in page_sig_widgets {
        if seen_ids.contains(&widget_id) {
            continue;
        }
        seen_ids.insert(widget_id);
        if let Ok(dict) = doc.get_dictionary(widget_id) {
            let name = dict_string(dict, b"T")
                .unwrap_or_else(|| format!("Signature_{}_{}", widget_id.0, widget_id.1));
            let inspection = inspect_sig_field_dict(
                &doc,
                pdf_bytes,
                dict,
                name,
                page_idx,
                rect,
                doc_mdp_sig_id,
            );
            results.push(inspection);
        }
    }

    Ok(results)
}

#[allow(clippy::too_many_arguments)]
fn collect_sig_fields_recursive(
    doc: &Document,
    pdf_bytes: &[u8],
    field_id: ObjectId,
    parent_name: &str,
    inherited_ft: Option<&[u8]>,
    widget_locations: &HashMap<ObjectId, (usize, [f32; 4])>,
    doc_mdp_sig_id: Option<ObjectId>,
    seen_ids: &mut HashSet<ObjectId>,
    results: &mut Vec<SignatureInspection>,
) {
    if !seen_ids.insert(field_id) {
        return;
    }
    let Ok(dict) = doc.get_dictionary(field_id) else {
        return;
    };

    let own_name = dict_string(dict, b"T");
    let full_name = match (parent_name.is_empty(), own_name) {
        (true, Some(n)) => n,
        (false, Some(n)) => format!("{parent_name}.{n}"),
        (false, None) => parent_name.to_string(),
        (true, None) => format!("Signature_{}_{}", field_id.0, field_id.1),
    };

    let ft: Option<&[u8]> = dict
        .get(b"FT")
        .ok()
        .and_then(|o| o.as_name().ok())
        .or(inherited_ft);

    // Check if this field has /Kids
    let kids: Vec<ObjectId> = dict
        .get(b"Kids")
        .ok()
        .and_then(|o| resolve_array(doc, o))
        .map(|arr| arr.iter().filter_map(|o| o.as_reference().ok()).collect())
        .unwrap_or_default();

    if ft == Some(b"Sig") {
        // Determine page_index and rect from either this object or its first widget kid
        let (page_idx, rect) = widget_locations
            .get(&field_id)
            .copied()
            .or_else(|| {
                kids.iter()
                    .find_map(|kid| widget_locations.get(kid).copied())
            })
            .unwrap_or_else(|| (0, extract_rect(doc, dict).unwrap_or([0.0; 4])));

        // Mark widget kids as seen so they aren't double-counted
        for kid in &kids {
            seen_ids.insert(*kid);
        }

        let inspection = inspect_sig_field_dict(
            doc,
            pdf_bytes,
            dict,
            full_name,
            page_idx,
            rect,
            doc_mdp_sig_id,
        );
        results.push(inspection);
    } else {
        for kid_id in kids {
            collect_sig_fields_recursive(
                doc,
                pdf_bytes,
                kid_id,
                &full_name,
                ft,
                widget_locations,
                doc_mdp_sig_id,
                seen_ids,
                results,
            );
        }
    }
}

fn inspect_sig_field_dict(
    doc: &Document,
    pdf_bytes: &[u8],
    field_dict: &Dictionary,
    field_name: String,
    page_index: usize,
    rect: [f32; 4],
    doc_mdp_sig_id: Option<ObjectId>,
) -> SignatureInspection {
    let v_obj = field_dict.get(b"V").ok();
    let v_id = v_obj.and_then(|o| o.as_reference().ok());
    let v_dict = v_obj.and_then(|o| resolve_dict(doc, o));

    let Some(sig_dict) = v_dict else {
        return SignatureInspection {
            field_name,
            page_index,
            rect,
            is_signed: false,
            status: SignatureStatus::Unsigned,
            signer_name: None,
            issuer: None,
            signing_time: None,
            reason: None,
            location: None,
            byte_range: None,
            has_doc_mdp_lock: false,
        };
    };

    let contents_bytes = sig_dict
        .get(b"Contents")
        .ok()
        .and_then(|o| o.as_str().ok())
        .map(|b| b.to_vec());

    let Some(contents) = contents_bytes.filter(|c| !c.is_empty() && c.iter().any(|&b| b != 0))
    else {
        return SignatureInspection {
            field_name,
            page_index,
            rect,
            is_signed: false,
            status: SignatureStatus::Unsigned,
            signer_name: None,
            issuer: None,
            signing_time: None,
            reason: None,
            location: None,
            byte_range: None,
            has_doc_mdp_lock: false,
        };
    };

    let v_name = dict_string(sig_dict, b"Name");
    let reason = dict_string(sig_dict, b"Reason");
    let location = dict_string(sig_dict, b"Location");
    let v_time = dict_string(sig_dict, b"M").map(|m| format_pdf_date(&m));
    let has_doc_mdp_lock = check_doc_mdp(doc, sig_dict, v_id, doc_mdp_sig_id);

    let byte_range = extract_byte_range(doc, sig_dict);
    let Some(br) = byte_range else {
        return SignatureInspection {
            field_name,
            page_index,
            rect,
            is_signed: true,
            status: SignatureStatus::ParseError("Missing or invalid /ByteRange".into()),
            signer_name: v_name,
            issuer: None,
            signing_time: v_time,
            reason,
            location,
            byte_range: None,
            has_doc_mdp_lock,
        };
    };

    let [o1, l1, o2, l2] = br;
    let end1 = o1.saturating_add(l1);
    let end2 = o2.saturating_add(l2);
    if end1 > pdf_bytes.len() || end2 > pdf_bytes.len() || end1 > o2 {
        return SignatureInspection {
            field_name,
            page_index,
            rect,
            is_signed: true,
            status: SignatureStatus::ParseError("ByteRange out of bounds".into()),
            signer_name: v_name,
            issuer: None,
            signing_time: v_time,
            reason,
            location,
            byte_range: Some(br),
            has_doc_mdp_lock,
        };
    }

    let mut signed_data = Vec::with_capacity(l1 + l2);
    signed_data.extend_from_slice(&pdf_bytes[o1..end1]);
    signed_data.extend_from_slice(&pdf_bytes[o2..end2]);

    match cms_builder::verify_detached_cms(&signed_data, &contents) {
        Ok(verify) => {
            let status = if verify.is_valid() {
                SignatureStatus::Valid
            } else {
                SignatureStatus::DigestMismatch
            };
            SignatureInspection {
                field_name,
                page_index,
                rect,
                is_signed: true,
                status,
                signer_name: verify.signer_cn.or(v_name),
                issuer: verify.issuer_cn,
                signing_time: verify.signing_time.or(v_time),
                reason,
                location,
                byte_range: Some(br),
                has_doc_mdp_lock,
            }
        }
        Err(e) => SignatureInspection {
            field_name,
            page_index,
            rect,
            is_signed: true,
            status: SignatureStatus::ParseError(e.to_string()),
            signer_name: v_name,
            issuer: None,
            signing_time: v_time,
            reason,
            location,
            byte_range: Some(br),
            has_doc_mdp_lock,
        },
    }
}

/// Sign a PDF byte buffer using any `PdfSigner` implementation.
///
/// Supports signing an existing unsigned `/FT /Sig` field (`appearance.field_name`) OR creating a
/// new signature field on `appearance.page_index` at `appearance.rect`. Generates a clean visible
/// `/AP /N` appearance stream when `appearance.visible` is true, patches `/ByteRange` and
/// `/Contents` in-place without shifting byte offsets, and embeds a standard RFC 5652
/// `adbe.pkcs7.detached` CMS signature.
pub fn sign_pdf_bytes(
    pdf_bytes: &[u8],
    signer: &dyn PdfSigner,
    appearance: &SignatureAppearance,
) -> SignResult<Vec<u8>> {
    let mut doc = Document::load_mem(pdf_bytes)
        .map_err(|e| SignError::Pdf(format!("Failed to parse PDF for signing: {e}")))?;

    let pages = doc.get_pages();
    let page_id = *pages.values().nth(appearance.page_index).ok_or_else(|| {
        SignError::Pdf(format!(
            "Page index {} out of range (document has {} pages)",
            appearance.page_index,
            pages.len()
        ))
    })?;

    let now = Utc::now();
    let pdf_date = now.format("D:%Y%m%d%H%M%SZ").to_string();
    let display_date = now.format("%Y-%m-%d %H:%M:%S UTC").to_string();
    let signer_cn = signer.subject_cn();

    // 1. Build signature dictionary with exact-length placeholder ByteRange & Contents
    let mut sig_dict = Dictionary::new();
    sig_dict.set("Type", Object::Name(b"Sig".to_vec()));
    sig_dict.set("Filter", Object::Name(b"Adobe.PPKLite".to_vec()));
    sig_dict.set("SubFilter", Object::Name(b"adbe.pkcs7.detached".to_vec()));
    sig_dict.set("Name", Object::string_literal(signer_cn.as_bytes()));
    if let Some(ref reason) = appearance.reason {
        sig_dict.set("Reason", Object::string_literal(reason.as_bytes()));
    }
    if let Some(ref location) = appearance.location {
        sig_dict.set("Location", Object::string_literal(location.as_bytes()));
    }
    if let Some(ref contact) = appearance.contact_info {
        sig_dict.set("ContactInfo", Object::string_literal(contact.as_bytes()));
    }
    sig_dict.set("M", Object::string_literal(pdf_date.as_bytes()));
    sig_dict.set(
        "ByteRange",
        Object::Array(vec![
            Object::Integer(0),
            Object::Integer(BR_SENTINEL_1),
            Object::Integer(BR_SENTINEL_2),
            Object::Integer(BR_SENTINEL_3),
        ]),
    );
    sig_dict.set(
        "Contents",
        Object::String(
            vec![0u8; CONTENTS_PLACEHOLDER_BYTES],
            StringFormat::Hexadecimal,
        ),
    );
    let sig_dict_id = doc.add_object(Object::Dictionary(sig_dict));

    // 2. Try to find an existing unsigned signature field if `appearance.field_name` is specified
    let existing_field_id = appearance
        .field_name
        .as_deref()
        .and_then(|target| find_existing_sig_field(&doc, target));

    if let Some(field_id) = existing_field_id {
        let field_rect = doc
            .get_dictionary(field_id)
            .ok()
            .and_then(|d| extract_rect(&doc, d))
            .unwrap_or(appearance.rect);

        let ap_stream_id = if appearance.visible {
            Some(build_appearance_xobject(
                &mut doc,
                field_rect,
                &signer_cn,
                &display_date,
                appearance.reason.as_deref(),
                appearance.location.as_deref(),
            ))
        } else {
            None
        };

        if let Ok(field_dict) = doc.get_dictionary_mut(field_id) {
            field_dict.set("V", Object::Reference(sig_dict_id));
            if let Some(ap_id) = ap_stream_id {
                let mut ap_dict = Dictionary::new();
                ap_dict.set("N", Object::Reference(ap_id));
                field_dict.set("AP", Object::Dictionary(ap_dict));
            }
        }
        ensure_acroform_sig_flags(&mut doc, None)?;
    } else {
        // Create a new signature widget field on `page_id`
        let field_name = appearance
            .field_name
            .clone()
            .unwrap_or_else(|| next_unique_sig_field_name(&doc));

        let ap_stream_id = if appearance.visible {
            Some(build_appearance_xobject(
                &mut doc,
                appearance.rect,
                &signer_cn,
                &display_date,
                appearance.reason.as_deref(),
                appearance.location.as_deref(),
            ))
        } else {
            None
        };

        let mut widget = Dictionary::new();
        widget.set("Type", Object::Name(b"Annot".to_vec()));
        widget.set("Subtype", Object::Name(b"Widget".to_vec()));
        widget.set("FT", Object::Name(b"Sig".to_vec()));
        widget.set("T", Object::string_literal(field_name.as_bytes()));
        widget.set("F", Object::Integer(132)); // Print (4) | Locked (128)
        widget.set(
            "Rect",
            Object::Array(vec![
                Object::Real(appearance.rect[0] as f64),
                Object::Real(appearance.rect[1] as f64),
                Object::Real(appearance.rect[2] as f64),
                Object::Real(appearance.rect[3] as f64),
            ]),
        );
        widget.set("P", Object::Reference(page_id));
        widget.set("V", Object::Reference(sig_dict_id));
        if let Some(ap_id) = ap_stream_id {
            let mut ap_dict = Dictionary::new();
            ap_dict.set("N", Object::Reference(ap_id));
            widget.set("AP", Object::Dictionary(ap_dict));
        }

        let widget_id = doc.add_object(Object::Dictionary(widget));
        attach_widget_to_page(&mut doc, page_id, widget_id)?;
        ensure_acroform_sig_flags(&mut doc, Some(widget_id))?;
    }

    // 3. Serialize PDF to memory
    let mut output = Vec::new();
    doc.save_to(&mut output)
        .map_err(|e| SignError::Pdf(format!("Failed to serialize PDF: {e}")))?;

    // 4. Locate our placeholder /ByteRange and /Contents <0000...> in the serialized bytes
    let br_placeholder = format!("[0 {BR_SENTINEL_1} {BR_SENTINEL_2} {BR_SENTINEL_3}]");
    let br_pos = find_subslice(&output, br_placeholder.as_bytes()).ok_or_else(|| {
        SignError::Pdf("Could not locate /ByteRange placeholder in serialized PDF".into())
    })?;

    let hex_placeholder_len = CONTENTS_PLACEHOLDER_BYTES * 2;
    let mut contents_needle = Vec::with_capacity(hex_placeholder_len + 2);
    contents_needle.push(b'<');
    contents_needle.extend(std::iter::repeat_n(b'0', hex_placeholder_len));
    contents_needle.push(b'>');

    // Search near the ByteRange placeholder (prefer after it, fall back to before it in the same dict)
    let lt_pos = find_subslice_from(&output, &contents_needle, br_pos)
        .or_else(|| find_subslice(&output, &contents_needle))
        .ok_or_else(|| {
            SignError::Pdf("Could not locate /Contents hex placeholder in serialized PDF".into())
        })?;
    let gt_pos = lt_pos + hex_placeholder_len + 1;

    // 5. Compute exact ByteRange and patch in-place (padded with spaces to exact placeholder length)
    let range2_start = gt_pos + 1;
    let range2_len = output.len() - range2_start;
    let br_actual = format!("[0 {lt_pos} {range2_start} {range2_len}]");
    if br_actual.len() > br_placeholder.len() {
        return Err(SignError::Pdf(
            "Computed /ByteRange exceeds placeholder length".into(),
        ));
    }
    let mut br_patched = br_actual.into_bytes();
    // Insert spaces right before the closing ']' so the PDF array syntax stays clean
    let pad = br_placeholder.len() - br_patched.len();
    if pad > 0 {
        let close_bracket = br_patched.pop().unwrap();
        br_patched.extend(std::iter::repeat_n(b' ', pad));
        br_patched.push(close_bracket);
    }
    output[br_pos..br_pos + br_placeholder.len()].copy_from_slice(&br_patched);

    // 6. Hash the exact two byte ranges and build detached CMS signature
    let mut data_to_sign = Vec::with_capacity(lt_pos + range2_len);
    data_to_sign.extend_from_slice(&output[..lt_pos]);
    data_to_sign.extend_from_slice(&output[range2_start..]);

    let cms_der = cms_builder::build_cms_with_signer_at(&data_to_sign, signer, now)?;
    if cms_der.len() > CONTENTS_PLACEHOLDER_BYTES {
        return Err(SignError::Pdf(format!(
            "CMS signature ({} bytes) exceeds reserved /Contents space ({} bytes)",
            cms_der.len(),
            CONTENTS_PLACEHOLDER_BYTES
        )));
    }

    // 7. Hex-encode CMS DER and write into /Contents <...> (zero-padded to exact placeholder length)
    let cms_hex = cms_builder::bytes_to_hex_upper(&cms_der);
    let content_start = lt_pos + 1;
    output[content_start..content_start + cms_hex.len()].copy_from_slice(cms_hex.as_bytes());
    // Remaining bytes in output[content_start + cms_hex.len() .. gt_pos] are already b'0'

    Ok(output)
}

/// Build a clean vector Form XObject (`/AP /N`) for a visible PDF signature.
fn build_appearance_xobject(
    doc: &mut Document,
    rect: [f32; 4],
    signer_cn: &str,
    display_date: &str,
    reason: Option<&str>,
    location: Option<&str>,
) -> ObjectId {
    let w = (rect[2] - rect[0]).abs().max(40.0);
    let h = (rect[3] - rect[1]).abs().max(20.0);

    // Standard Type1 Helvetica font resource
    let mut font_dict = Dictionary::new();
    font_dict.set("Type", Object::Name(b"Font".to_vec()));
    font_dict.set("Subtype", Object::Name(b"Type1".to_vec()));
    font_dict.set("BaseFont", Object::Name(b"Helvetica".to_vec()));
    let font_id = doc.add_object(Object::Dictionary(font_dict));

    let mut font_bold_dict = Dictionary::new();
    font_bold_dict.set("Type", Object::Name(b"Font".to_vec()));
    font_bold_dict.set("Subtype", Object::Name(b"Type1".to_vec()));
    font_bold_dict.set("BaseFont", Object::Name(b"Helvetica-Bold".to_vec()));
    let font_bold_id = doc.add_object(Object::Dictionary(font_bold_dict));

    let mut fonts = Dictionary::new();
    fonts.set("F1", Object::Reference(font_id));
    fonts.set("F2", Object::Reference(font_bold_id));

    let mut resources = Dictionary::new();
    resources.set("Font", Object::Dictionary(fonts));

    // Rounded rectangle corner radius
    let r = (h * 0.12).clamp(2.0, 6.0);
    let m = 0.75_f32; // margin
    let x0 = m;
    let y0 = m;
    let x1 = w - m;
    let y1 = h - m;
    let k = r * 0.552_284_8; // cubic Bezier approximation for 90° arc

    let mut ops = String::new();
    // Soft light-blue/slate fill & subtle slate-blue border
    ops.push_str("q\n");
    ops.push_str("0.95 0.97 1.00 rg\n");
    ops.push_str("0.32 0.48 0.70 RG\n");
    ops.push_str("1.0 w\n");
    ops.push_str(&format!(
        "{:.2} {:.2} m\n",
        x0 + r,
        y0
    ));
    ops.push_str(&format!("{:.2} {:.2} l\n", x1 - r, y0));
    ops.push_str(&format!(
        "{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c\n",
        x1 - r + k,
        y0,
        x1,
        y0 + r - k,
        x1,
        y0 + r
    ));
    ops.push_str(&format!("{:.2} {:.2} l\n", x1, y1 - r));
    ops.push_str(&format!(
        "{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c\n",
        x1,
        y1 - r + k,
        x1 - r + k,
        y1,
        x1 - r,
        y1
    ));
    ops.push_str(&format!("{:.2} {:.2} l\n", x0 + r, y1));
    ops.push_str(&format!(
        "{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c\n",
        x0 + r - k,
        y1,
        x0,
        y1 - r + k,
        x0,
        y1 - r
    ));
    ops.push_str(&format!("{:.2} {:.2} l\n", x0, y0 + r));
    ops.push_str(&format!(
        "{:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c\n",
        x0,
        y0 + r - k,
        x0 + r - k,
        y0,
        x0 + r,
        y0
    ));
    ops.push_str("B\n");

    // Left accent stripe
    let accent_x = x0 + 4.0;
    let accent_y = y0 + 5.0;
    let accent_h = (h - 10.0).max(4.0);
    ops.push_str("0.20 0.42 0.72 rg\n");
    ops.push_str(&format!(
        "{accent_x:.2} {accent_y:.2} 3.0 {accent_h:.2} re f\n"
    ));

    // Text lines
    let mut lines: Vec<(bool, String)> = vec![
        (true, format!("Digitally signed by {signer_cn}")),
        (false, format!("Date: {display_date}")),
    ];
    if let Some(r_str) = reason.filter(|s| !s.is_empty()) {
        lines.push((false, format!("Reason: {r_str}")));
    }
    if let Some(l_str) = location.filter(|s| !s.is_empty()) {
        lines.push((false, format!("Location: {l_str}")));
    }

    let num_lines = lines.len() as f32;
    let available_h = (h - 10.0).max(10.0);
    let line_step = (available_h / num_lines).clamp(7.0, 14.0);
    let title_size = (line_step * 0.78).clamp(6.5, 10.5);
    let body_size = (line_step * 0.68).clamp(6.0, 8.5);
    let text_x = x0 + 11.0;
    let mut text_y = h - 6.0 - title_size;

    for (is_title, text) in lines {
        let (font_key, size, color) = if is_title {
            ("F2", title_size, "0.10 0.16 0.28 rg")
        } else {
            ("F1", body_size, "0.28 0.35 0.45 rg")
        };
        ops.push_str("BT\n");
        ops.push_str(&format!("{color}\n"));
        ops.push_str(&format!("/{font_key} {size:.2} Tf\n"));
        ops.push_str(&format!("{text_x:.2} {text_y:.2} Td\n"));
        ops.push_str(&format!("({}) Tj\n", escape_pdf_string(&text)));
        ops.push_str("ET\n");
        text_y -= line_step;
    }

    ops.push_str("Q\n");

    let mut xobj_dict = Dictionary::new();
    xobj_dict.set("Type", Object::Name(b"XObject".to_vec()));
    xobj_dict.set("Subtype", Object::Name(b"Form".to_vec()));
    xobj_dict.set("FormType", Object::Integer(1));
    xobj_dict.set(
        "BBox",
        Object::Array(vec![
            Object::Real(0.0),
            Object::Real(0.0),
            Object::Real(w as f64),
            Object::Real(h as f64),
        ]),
    );
    xobj_dict.set("Resources", Object::Dictionary(resources));

    let stream = Stream::new(xobj_dict, ops.into_bytes());
    doc.add_object(Object::Stream(stream))
}

fn attach_widget_to_page(
    doc: &mut Document,
    page_id: ObjectId,
    widget_id: ObjectId,
) -> SignResult<()> {
    // Handle both direct /Annots array and indirect reference to an /Annots array
    let existing_annots_ref = doc
        .get_dictionary(page_id)
        .ok()
        .and_then(|d| d.get(b"Annots").ok())
        .and_then(|o| o.as_reference().ok());

    if let Some(annots_arr_id) = existing_annots_ref
        && let Ok(Object::Array(arr)) = doc.get_object_mut(annots_arr_id) {
            arr.push(Object::Reference(widget_id));
            return Ok(());
        }

    let page_dict = doc
        .get_dictionary_mut(page_id)
        .map_err(|e| SignError::Pdf(format!("Failed to access page dictionary: {e}")))?;

    if let Ok(Object::Array(arr)) = page_dict.get_mut(b"Annots") {
        arr.push(Object::Reference(widget_id));
    } else {
        page_dict.set("Annots", Object::Array(vec![Object::Reference(widget_id)]));
    }
    Ok(())
}

fn ensure_acroform_sig_flags(
    doc: &mut Document,
    new_field_id: Option<ObjectId>,
) -> SignResult<()> {
    let catalog_id = doc
        .trailer
        .get(b"Root")
        .and_then(Object::as_reference)
        .map_err(|e| SignError::Pdf(format!("Missing /Root catalog: {e}")))?;

    let existing_acroform_ref = doc
        .get_dictionary(catalog_id)
        .ok()
        .and_then(|c| c.get(b"AcroForm").ok())
        .and_then(|o| o.as_reference().ok());

    if let Some(af_id) = existing_acroform_ref {
        let fields_ref = doc
            .get_dictionary(af_id)
            .ok()
            .and_then(|d| d.get(b"Fields").ok())
            .and_then(|o| o.as_reference().ok());

        if let (Some(fid), Some(fields_arr_id)) = (new_field_id, fields_ref) {
            if let Ok(Object::Array(arr)) = doc.get_object_mut(fields_arr_id) {
                arr.push(Object::Reference(fid));
            }
            if let Ok(af_dict) = doc.get_dictionary_mut(af_id) {
                af_dict.set("SigFlags", Object::Integer(3));
            }
            return Ok(());
        }

        if let Ok(af_dict) = doc.get_dictionary_mut(af_id) {
            af_dict.set("SigFlags", Object::Integer(3));
            if let Some(fid) = new_field_id {
                if let Ok(Object::Array(arr)) = af_dict.get_mut(b"Fields") {
                    arr.push(Object::Reference(fid));
                } else {
                    af_dict.set("Fields", Object::Array(vec![Object::Reference(fid)]));
                }
            }
        }
        return Ok(());
    }

    // Inline /AcroForm dictionary in catalog, or create a new one
    let has_inline_acroform = doc
        .get_dictionary(catalog_id)
        .ok()
        .and_then(|c| c.get(b"AcroForm").ok())
        .map(|o| matches!(o, Object::Dictionary(_)))
        .unwrap_or(false);

    if has_inline_acroform {
        if let Ok(catalog) = doc.get_dictionary_mut(catalog_id)
            && let Ok(Object::Dictionary(af_dict)) = catalog.get_mut(b"AcroForm") {
                af_dict.set("SigFlags", Object::Integer(3));
                if let Some(fid) = new_field_id {
                    if let Ok(Object::Array(arr)) = af_dict.get_mut(b"Fields") {
                        arr.push(Object::Reference(fid));
                    } else {
                        af_dict.set("Fields", Object::Array(vec![Object::Reference(fid)]));
                    }
                }
            }
    } else {
        let mut af_dict = Dictionary::new();
        af_dict.set("SigFlags", Object::Integer(3));
        let fields = match new_field_id {
            Some(fid) => vec![Object::Reference(fid)],
            None => Vec::new(),
        };
        af_dict.set("Fields", Object::Array(fields));
        let af_id = doc.add_object(Object::Dictionary(af_dict));
        if let Ok(catalog) = doc.get_dictionary_mut(catalog_id) {
            catalog.set("AcroForm", Object::Reference(af_id));
        }
    }

    Ok(())
}

fn find_existing_sig_field(doc: &Document, target_name: &str) -> Option<ObjectId> {
    // Walk /AcroForm /Fields first
    if let Ok(catalog) = doc.catalog()
        && let Ok(af_obj) = catalog.get(b"AcroForm")
            && let Some(af_dict) = resolve_dict(doc, af_obj)
                && let Ok(fields_obj) = af_dict.get(b"Fields")
                    && let Some(fields_arr) = resolve_array(doc, fields_obj) {
                        for f in fields_arr {
                            if let Ok(fid) = f.as_reference()
                                && let Some(found) =
                                    find_sig_field_recursive(doc, fid, "", None, target_name)
                                {
                                    return Some(found);
                                }
                        }
                    }

    // Fallback: scan page /Annots
    for &page_id in doc.get_pages().values() {
        if let Ok(page_dict) = doc.get_dictionary(page_id)
            && let Ok(annots_obj) = page_dict.get(b"Annots")
                && let Some(annots) = resolve_array(doc, annots_obj) {
                    for a in annots {
                        if let Ok(aid) = a.as_reference()
                            && let Ok(dict) = doc.get_dictionary(aid)
                                && is_sig_field(doc, dict)
                                    && dict_string(dict, b"T").as_deref() == Some(target_name)
                                {
                                    return Some(aid);
                                }
                    }
                }
    }
    None
}

fn find_sig_field_recursive(
    doc: &Document,
    field_id: ObjectId,
    parent_name: &str,
    inherited_ft: Option<&[u8]>,
    target_name: &str,
) -> Option<ObjectId> {
    let dict = doc.get_dictionary(field_id).ok()?;
    let own_name = dict_string(dict, b"T");
    let full_name = match (parent_name.is_empty(), own_name.as_deref()) {
        (true, Some(n)) => n.to_string(),
        (false, Some(n)) => format!("{parent_name}.{n}"),
        (false, None) => parent_name.to_string(),
        (true, None) => String::new(),
    };

    let ft = dict
        .get(b"FT")
        .ok()
        .and_then(|o| o.as_name().ok())
        .or(inherited_ft);

    if ft == Some(b"Sig") && (full_name == target_name || own_name.as_deref() == Some(target_name))
    {
        return Some(field_id);
    }

    if let Ok(kids_obj) = dict.get(b"Kids")
        && let Some(kids) = resolve_array(doc, kids_obj) {
            for k in kids {
                if let Ok(kid_id) = k.as_reference()
                    && let Some(found) =
                        find_sig_field_recursive(doc, kid_id, &full_name, ft, target_name)
                    {
                        return Some(found);
                    }
            }
        }
    None
}

fn next_unique_sig_field_name(doc: &Document) -> String {
    let mut existing: HashSet<String> = HashSet::new();
    for obj in doc.objects.values() {
        if let Object::Dictionary(dict) = obj
            && let Some(name) = dict_string(dict, b"T") {
                existing.insert(name);
            }
    }
    let mut idx = 1usize;
    loop {
        let candidate = format!("Signature{idx}");
        if !existing.contains(&candidate) {
            return candidate;
        }
        idx += 1;
    }
}

// ---------------------------------------------------------------------------
// PDF helper utilities
// ---------------------------------------------------------------------------

fn resolve_dict<'a>(doc: &'a Document, obj: &'a Object) -> Option<&'a Dictionary> {
    match obj {
        Object::Dictionary(d) => Some(d),
        Object::Reference(id) => doc.get_dictionary(*id).ok(),
        _ => None,
    }
}

fn resolve_array<'a>(doc: &'a Document, obj: &'a Object) -> Option<&'a Vec<Object>> {
    match obj {
        Object::Array(a) => Some(a),
        Object::Reference(id) => doc.get_object(*id).ok().and_then(|o| o.as_array().ok()),
        _ => None,
    }
}

fn is_sig_field(doc: &Document, dict: &Dictionary) -> bool {
    if dict.get(b"FT").ok().and_then(|o| o.as_name().ok()) == Some(b"Sig") {
        return true;
    }
    // Check parent /FT inheritance
    if let Ok(parent_ref) = dict.get(b"Parent").and_then(Object::as_reference)
        && let Ok(parent_dict) = doc.get_dictionary(parent_ref) {
            return is_sig_field(doc, parent_dict);
        }
    false
}

fn extract_rect(doc: &Document, dict: &Dictionary) -> Option<[f32; 4]> {
    let rect_obj = dict.get(b"Rect").ok()?;
    let arr = resolve_array(doc, rect_obj)?;
    if arr.len() < 4 {
        return None;
    }
    let mut out = [0.0f32; 4];
    for (i, item) in arr.iter().take(4).enumerate() {
        out[i] = match item {
            Object::Real(f) => *f as f32,
            Object::Integer(n) => *n as f32,
            _ => return None,
        };
    }
    Some(out)
}

fn extract_byte_range(doc: &Document, sig_dict: &Dictionary) -> Option<[usize; 4]> {
    let br_obj = sig_dict.get(b"ByteRange").ok()?;
    let arr = resolve_array(doc, br_obj)?;
    if arr.len() != 4 {
        return None;
    }
    let mut out = [0usize; 4];
    for (i, item) in arr.iter().enumerate() {
        let n = item.as_i64().ok()?;
        if n < 0 {
            return None;
        }
        out[i] = n as usize;
    }
    Some(out)
}

fn dict_string(dict: &Dictionary, key: &[u8]) -> Option<String> {
    let obj = dict.get(key).ok()?;
    let bytes = obj.as_str().ok()?;
    // Handle UTF-16BE BOM (FE FF)
    if bytes.len() >= 2 && bytes[0] == 0xFE && bytes[1] == 0xFF {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>().0.iter()
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        Some(String::from_utf16_lossy(&units))
    } else {
        Some(String::from_utf8_lossy(bytes).into_owned())
    }
}

fn find_root_doc_mdp_id(doc: &Document) -> Option<ObjectId> {
    let catalog = doc.catalog().ok()?;
    let perms_obj = catalog.get(b"Perms").ok()?;
    let perms_dict = resolve_dict(doc, perms_obj)?;
    perms_dict.get(b"DocMDP").ok()?.as_reference().ok()
}

fn check_doc_mdp(
    doc: &Document,
    sig_dict: &Dictionary,
    sig_id: Option<ObjectId>,
    root_doc_mdp_id: Option<ObjectId>,
) -> bool {
    if sig_id.is_some() && sig_id == root_doc_mdp_id {
        return true;
    }
    if let Ok(ref_obj) = sig_dict.get(b"Reference")
        && let Some(arr) = resolve_array(doc, ref_obj) {
            for item in arr {
                if let Some(ref_dict) = resolve_dict(doc, item)
                    && ref_dict
                        .get(b"TransformMethod")
                        .ok()
                        .and_then(|o| o.as_name().ok())
                        == Some(b"DocMDP")
                    {
                        return true;
                    }
            }
        }
    false
}

fn format_pdf_date(raw: &str) -> String {
    let s = raw.strip_prefix("D:").unwrap_or(raw);
    if s.len() >= 14 {
        format!(
            "{}-{}-{} {}:{}:{} UTC",
            &s[0..4],
            &s[4..6],
            &s[6..8],
            &s[8..10],
            &s[10..12],
            &s[12..14]
        )
    } else {
        raw.to_string()
    }
}

fn escape_pdf_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            _ => out.push(' '),
        }
    }
    out
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    find_subslice_from(haystack, needle, 0)
}

fn find_subslice_from(haystack: &[u8], needle: &[u8], start: usize) -> Option<usize> {
    if needle.is_empty() || start >= haystack.len() || needle.len() > haystack.len() - start {
        return None;
    }
    haystack[start..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|pos| start + pos)
}
