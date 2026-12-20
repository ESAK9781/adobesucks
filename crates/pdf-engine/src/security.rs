//! PDF security inspection & restriction stripping engine.
//!
//! Inspects and removes:
//! - `/Encrypt` dictionary & `lopdf` `encryption_state` (owner-password restrictions)
//! - `/Root /Perms` (`/DocMDP`, `/UR`, `/UR3` Adobe Reader Usage Rights DRM)
//! - Signature `/Lock` dictionaries and `/FieldMDP` transform references
//! - `ReadOnly` (`/Ff` bit 0) flags forced onto form fields

use crate::pages::{
    as_dict_any, as_dict_any_mut, dict_get_array, dict_get_dict, dict_get_i64,
    dict_get_name, dict_get_text, page_annot_ids, page_ids, resolve, MAX_DEPTH,
};
use crate::types::*;
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::HashSet;

const PERM_PRINT: i64 = 1 << 2;
const PERM_MODIFY: i64 = 1 << 3;
const PERM_COPY: i64 = 1 << 4;
const PERM_ANNOTATE: i64 = 1 << 5;
const PERM_FILL_FORMS: i64 = 1 << 8;

const FF_READ_ONLY: i64 = 1 << 0;

fn describe_encryption_dict(doc: &Document, enc: &Dictionary) -> String {
    let filter = dict_get_name(doc, enc, b"Filter")
        .map(|n| String::from_utf8_lossy(&n).into_owned())
        .unwrap_or_else(|| "Standard".to_string());
    let v = dict_get_i64(doc, enc, b"V").unwrap_or(0);
    let r = dict_get_i64(doc, enc, b"R").unwrap_or(0);
    let len = dict_get_i64(doc, enc, b"Length");

    let cipher = match v {
        1 => "RC4-40".to_string(),
        2 => format!("RC4-{}", len.unwrap_or(128)),
        4 => {
            // Check /CF /StdCF /CFM if present
            let cfm = dict_get_dict(doc, enc, b"CF")
                .and_then(|cf| dict_get_dict(doc, cf, b"StdCF"))
                .and_then(|stdcf| dict_get_name(doc, stdcf, b"CFM"));
            match cfm.as_deref() {
                Some(b"AESV2") => "AES-128".to_string(),
                Some(b"V2") => "RC4-128".to_string(),
                _ => "AES-128/RC4-128".to_string(),
            }
        }
        5 => "AES-256".to_string(),
        other => format!("V{other}"),
    };
    format!("{filter} ({cipher}, V={v}, R={r})")
}

fn describe_encryption_state(state: &lopdf::EncryptionState) -> String {
    let v = state.version();
    let r = state.revision();
    let len = state.key_length().map(|l| l * 8);
    let cipher = match v {
        1 => "RC4-40".to_string(),
        2 => format!("RC4-{}", len.unwrap_or(128)),
        4 => "AES-128".to_string(),
        5 => "AES-256".to_string(),
        other => format!("V{other}"),
    };
    format!("Standard ({cipher}, V={v}, R={r})")
}

fn apply_permissions(report: &mut SecurityReport, p: i64) {
    report.permissions_raw = Some(p);
    report.can_print = (p & PERM_PRINT) != 0;
    report.can_modify = (p & PERM_MODIFY) != 0;
    report.can_copy = (p & PERM_COPY) != 0;
    report.can_annotate = (p & PERM_ANNOTATE) != 0;
    report.can_fill_forms = (p & PERM_FILL_FORMS) != 0;
    report.has_owner_restrictions = !(report.can_print
        && report.can_modify
        && report.can_copy
        && report.can_annotate
        && report.can_fill_forms);
}

/// Check if a field dictionary represents an already-signed signature field.
fn is_signed_sig_field(doc: &Document, dict: &Dictionary, inherited_ft: Option<&[u8]>) -> bool {
    let ft = dict_get_name(doc, dict, b"FT");
    let eff_ft = ft.as_deref().or(inherited_ft);
    if eff_ft != Some(b"Sig") {
        return false;
    }
    if let Some(v_dict) = dict_get_dict(doc, dict, b"V") {
        return v_dict.has(b"Contents") || v_dict.has(b"ByteRange");
    }
    false
}

/// Check if a signature value dictionary has any `/FieldMDP` transform in `/Reference`.
fn sig_dict_has_field_mdp(doc: &Document, sig: &Dictionary) -> bool {
    let Some(refs) = dict_get_array(doc, sig, b"Reference") else {
        return false;
    };
    for r in refs {
        if let Some(rd) = as_dict_any(resolve(doc, r)) {
            if dict_get_name(doc, rd, b"TransformMethod").as_deref() == Some(b"FieldMDP") {
                return true;
            }
        }
    }
    false
}

fn inspect_field_tree(
    doc: &Document,
    obj: &Object,
    parent_name: &str,
    inherited_ft: Option<&[u8]>,
    inherited_ff: i64,
    seen: &mut HashSet<ObjectId>,
    report: &mut SecurityReport,
    depth: usize,
) {
    if depth > MAX_DEPTH {
        return;
    }
    if let Object::Reference(id) = obj {
        if !seen.insert(*id) {
            return;
        }
    }
    let Some(dict) = as_dict_any(resolve(doc, obj)) else {
        return;
    };

    let own_t = dict_get_text(doc, dict, b"T");
    let full_name = match (&own_t, parent_name.is_empty()) {
        (Some(t), true) => t.clone(),
        (Some(t), false) => format!("{parent_name}.{t}"),
        (None, _) => parent_name.to_string(),
    };

    let own_ft = dict_get_name(doc, dict, b"FT");
    let eff_ft = own_ft.as_deref().or(inherited_ft);
    let eff_ff = dict_get_i64(doc, dict, b"Ff").unwrap_or(inherited_ff);

    let has_lock = dict.has(b"Lock");
    let mut has_fmdp = false;
    if let Some(v_dict) = dict_get_dict(doc, dict, b"V") {
        if sig_dict_has_field_mdp(doc, v_dict) {
            has_fmdp = true;
            report.has_field_mdp_locks = true;
        }
    }
    if has_lock || has_fmdp {
        let label = if full_name.is_empty() {
            "<unnamed signature>".to_string()
        } else {
            full_name.clone()
        };
        if !report.locked_signature_fields.contains(&label) {
            report.locked_signature_fields.push(label);
        }
        if has_lock {
            report.has_field_mdp_locks = true;
        }
    }

    let kids = dict_get_array(doc, dict, b"Kids");
    let has_child_fields = kids
        .map(|arr| {
            arr.iter().any(|k| {
                as_dict_any(resolve(doc, k))
                    .map(|kd| kd.has(b"T") || kd.has(b"Kids"))
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false);

    if !has_child_fields {
        // Terminal field: check ReadOnly flag.
        if (eff_ff & FF_READ_ONLY) != 0 {
            report.readonly_form_fields += 1;
        }
    }

    if let Some(kids) = kids {
        for kid in kids {
            inspect_field_tree(doc, kid, &full_name, eff_ft, eff_ff, seen, report, depth + 1);
        }
    }
}

/// Inspect all security restrictions, encryption, DRM, and field locks on a PDF.
pub fn inspect_security(doc: &Document) -> SecurityReport {
    let mut report = SecurityReport {
        can_print: true,
        can_modify: true,
        can_copy: true,
        can_annotate: true,
        can_fill_forms: true,
        ..Default::default()
    };

    // 1. Encryption & permissions
    if let Ok(enc) = doc.get_encrypted() {
        report.is_encrypted = true;
        report.encryption_algorithm = Some(describe_encryption_dict(doc, enc));
        if let Some(p) = dict_get_i64(doc, enc, b"P") {
            apply_permissions(&mut report, p);
        } else {
            report.has_owner_restrictions = true;
        }
    } else if let Some(ref state) = doc.encryption_state {
        // lopdf auto-decrypts empty-user-password PDFs on load and records encryption_state.
        report.is_encrypted = true;
        report.encryption_algorithm = Some(describe_encryption_state(state));
        apply_permissions(&mut report, state.permissions().bits() as i64);
    }

    // 2. Catalog /Perms (DocMDP, UR, UR3)
    if let Ok(cat) = doc.catalog() {
        if let Some(perms) = dict_get_dict(doc, cat, b"Perms") {
            if perms.has(b"DocMDP") {
                report.has_doc_mdp_lock = true;
            }
            if perms.has(b"UR") || perms.has(b"UR3") {
                report.has_usage_rights_drm = true;
            }
        }
    }

    // 3. Walk AcroForm fields
    let mut seen = HashSet::new();
    if let Ok(cat) = doc.catalog() {
        if let Some(acro) = dict_get_dict(doc, cat, b"AcroForm") {
            if let Some(fields) = dict_get_array(doc, acro, b"Fields") {
                for f in fields {
                    inspect_field_tree(doc, f, "", None, 0, &mut seen, &mut report, 0);
                }
            }
        }
    }

    // 4. Also scan page widget annotations not listed under /AcroForm /Fields
    for pid in page_ids(doc) {
        for aid in page_annot_ids(doc, pid) {
            if seen.contains(&aid) {
                continue;
            }
            let Some(ad) = doc.objects.get(&aid).and_then(as_dict_any) else {
                continue;
            };
            if dict_get_name(doc, ad, b"Subtype").as_deref() == Some(b"Widget") {
                inspect_field_tree(
                    doc,
                    &Object::Reference(aid),
                    "",
                    None,
                    0,
                    &mut seen,
                    &mut report,
                    0,
                );
            }
        }
    }

    report
}

/// Remove `/FieldMDP` entries from a `/Reference` array inside a dictionary.
/// Returns the number of `/FieldMDP` references removed.
fn strip_field_mdp_from_dict(doc: &mut Document, dict_id: ObjectId) -> usize {
    let refs = doc
        .objects
        .get(&dict_id)
        .and_then(as_dict_any)
        .and_then(|d| dict_get_array(doc, d, b"Reference"))
        .cloned();
    let Some(refs) = refs else {
        return 0;
    };

    let mut kept = Vec::with_capacity(refs.len());
    let mut removed = 0usize;
    for r in refs {
        let is_fmdp = as_dict_any(resolve(doc, &r))
            .and_then(|rd| dict_get_name(doc, rd, b"TransformMethod"))
            .as_deref()
            == Some(b"FieldMDP");
        if is_fmdp {
            removed += 1;
        } else {
            kept.push(r);
        }
    }

    if removed > 0 {
        if let Some(d) = doc.objects.get_mut(&dict_id).and_then(as_dict_any_mut) {
            if kept.is_empty() {
                d.remove(b"Reference");
            } else {
                d.set("Reference", Object::Array(kept));
            }
        }
    }
    removed
}

/// Strip all security restrictions, encryption (empty user password), `/Perms`,
/// `/Lock`, `/FieldMDP`, and `ReadOnly` flags from the document.
pub fn strip_all_restrictions(doc: &mut Document) -> PdfResult<StripReport> {
    let mut report = StripReport::default();

    // 1. Encryption
    if doc.is_encrypted() {
        match doc.decrypt("") {
            Ok(()) => {
                report.removed_encryption = true;
                report
                    .notes
                    .push("Decrypted document using empty user password and removed /Encrypt".into());
            }
            Err(e) => {
                return Err(PdfError::Security(format!(
                    "Document requires a non-empty user password to decrypt: {e}"
                )));
            }
        }
    } else if doc.was_encrypted() {
        report.removed_encryption = true;
        report
            .notes
            .push("Cleared loaded encryption state (owner-password restrictions removed)".into());
    }
    // Ensure /Encrypt is gone from trailer and encryption_state is cleared.
    if let Some(enc_obj) = doc.trailer.remove(b"Encrypt") {
        if let Ok(enc_id) = enc_obj.as_reference() {
            doc.objects.remove(&enc_id);
        }
        report.removed_encryption = true;
    }
    doc.encryption_state = None;

    // 2. Remove /Root /Perms (DocMDP, UR, UR3)
    let perms_info = doc.catalog().ok().and_then(|cat| {
        dict_get_dict(doc, cat, b"Perms").map(|p| {
            (
                p.has(b"DocMDP"),
                p.has(b"UR") || p.has(b"UR3"),
                cat.get(b"Perms").ok().and_then(|o| o.as_reference().ok()),
            )
        })
    });
    if let Some((has_doc_mdp, has_ur, perms_ref)) = perms_info {
        if let Ok(cat) = doc.catalog_mut() {
            cat.remove(b"Perms");
        }
        if let Some(pid) = perms_ref {
            doc.objects.remove(&pid);
        }
        report.removed_perms_dict = true;
        report.removed_doc_mdp = has_doc_mdp;
        report.removed_usage_rights = has_ur;
        report.notes.push(format!(
            "Removed /Root /Perms dictionary (DocMDP={has_doc_mdp}, UsageRights={has_ur})"
        ));
    }

    // 3. Collect signed signature field object ids so we don't accidentally
    //    corrupt signed signature fields while still removing their /Lock and /FieldMDP.
    let mut signed_sig_ids: HashSet<ObjectId> = HashSet::new();
    let all_ids: Vec<ObjectId> = doc.objects.keys().copied().collect();
    for &id in &all_ids {
        if let Some(d) = doc.objects.get(&id).and_then(as_dict_any) {
            if is_signed_sig_field(doc, d, None) {
                signed_sig_ids.insert(id);
            }
        }
    }

    // 4. Walk all indirect dictionary objects: remove /Lock, strip /FieldMDP, clear ReadOnly on non-signed fields
    for id in all_ids {
        // Strip /FieldMDP inside any signature /Reference array
        let removed_fmdp = strip_field_mdp_from_dict(doc, id);
        report.removed_field_mdp += removed_fmdp;

        let is_signed = signed_sig_ids.contains(&id);
        let is_field_or_widget = doc
            .objects
            .get(&id)
            .and_then(as_dict_any)
            .map(|d| {
                d.has(b"FT")
                    || d.has(b"T")
                    || d.has(b"Ff")
                    || dict_get_name(doc, d, b"Subtype").as_deref() == Some(b"Widget")
            })
            .unwrap_or(false);

        if let Some(d) = doc.objects.get_mut(&id).and_then(as_dict_any_mut) {
            if d.remove(b"Lock").is_some() {
                report.removed_lock_dicts += 1;
            }
            if is_field_or_widget && !is_signed {
                if let Ok(Object::Integer(ff)) = d.get(b"Ff").cloned() {
                    if (ff & FF_READ_ONLY) != 0 {
                        d.set("Ff", ff & !FF_READ_ONLY);
                        report.unlocked_readonly_fields += 1;
                    }
                }
            }
        }
    }

    if report.removed_lock_dicts > 0 {
        report
            .notes
            .push(format!("Removed {} /Lock dictionaries", report.removed_lock_dicts));
    }
    if report.removed_field_mdp > 0 {
        report
            .notes
            .push(format!("Removed {} /FieldMDP signature references", report.removed_field_mdp));
    }
    if report.unlocked_readonly_fields > 0 {
        report.notes.push(format!(
            "Cleared ReadOnly flag on {} form fields",
            report.unlocked_readonly_fields
        ));
    }

    Ok(report)
}

/// Apply a document-level lock: marks AcroForm field nodes `ReadOnly` (`Ff |= 1`) while
/// preserving inherited flags (never adding `/Ff` to child kid widgets that inherit from their
/// parent), and merges a `/DocMDP` lock entry into `/Root /Perms`.
/// Returns the number of form fields locked. Reversible via `strip_all_restrictions`.
pub fn apply_pdf_lock(doc: &mut Document) -> PdfResult<usize> {
    let mut locked_fields = 0usize;
    let mut seen = HashSet::new();
    // Pairs of (object_id, effective_inherited_ff) for actual field nodes only.
    let mut to_lock: Vec<(ObjectId, i64)> = Vec::new();

    fn collect_field_nodes(
        doc: &Document,
        obj: &Object,
        inherited_ff: i64,
        seen: &mut HashSet<ObjectId>,
        out: &mut Vec<(ObjectId, i64)>,
        depth: usize,
    ) {
        if depth > MAX_DEPTH {
            return;
        }
        let Ok(id) = obj.as_reference() else {
            return;
        };
        if !seen.insert(id) {
            return;
        }
        let Some(d) = doc.objects.get(&id).and_then(as_dict_any) else {
            return;
        };
        let own_ff = d.get(b"Ff").ok().and_then(|o| o.as_i64().ok());
        let eff_ff = own_ff.unwrap_or(inherited_ff);
        let has_t = d.has(b"T");
        let has_kids = dict_get_array(doc, d, b"Kids").is_some_and(|k| !k.is_empty());

        // Only lock actual field nodes (/T) or standalone top-level widget fields (depth == 0 without /Parent).
        // Never write /Ff onto child kid widgets that inherit /Ff from their parent (e.g. radio options),
        // which would shadow the parent's Radio/Multiline/Combo flags.
        if has_t || (depth == 0 && !d.has(b"Parent")) {
            out.push((id, eff_ff));
        }

        if has_kids && let Some(kids) = dict_get_array(doc, d, b"Kids") {
            for k in kids {
                collect_field_nodes(doc, k, eff_ff, seen, out, depth + 1);
            }
        }
    }

    if let Ok(cat) = doc.catalog()
        && let Some(acro) = dict_get_dict(doc, cat, b"AcroForm")
        && let Some(fields) = dict_get_array(doc, acro, b"Fields")
    {
        for f in fields {
            collect_field_nodes(doc, f, 0, &mut seen, &mut to_lock, 0);
        }
    }
    for pid in page_ids(doc) {
        for aid in page_annot_ids(doc, pid) {
            if seen.contains(&aid) {
                continue;
            }
            if let Some(d) = doc.objects.get(&aid).and_then(as_dict_any)
                && dict_get_name(doc, d, b"Subtype").as_deref() == Some(b"Widget")
                && !d.has(b"Parent")
            {
                collect_field_nodes(doc, &Object::Reference(aid), 0, &mut seen, &mut to_lock, 0);
            }
        }
    }

    for (id, eff_ff) in to_lock {
        if let Some(Object::Dictionary(d)) = doc.objects.get_mut(&id) {
            if eff_ff & (FF_READ_ONLY as i64) == 0 {
                d.set("Ff", Object::Integer(eff_ff | (FF_READ_ONLY as i64)));
                locked_fields += 1;
            }
        }
    }

    let mut sig_marker = Dictionary::new();
    sig_marker.set("Type", Object::Name(b"Sig".to_vec()));
    sig_marker.set(
        "Reason",
        Object::String(b"Locked by adobesucks".to_vec(), lopdf::StringFormat::Literal),
    );
    let sig_id = doc.add_object(Object::Dictionary(sig_marker));

    // Merge /DocMDP into any existing /Perms dictionary so other entries (e.g. UR3) aren't clobbered.
    let existing_perms_ref = doc
        .catalog()
        .ok()
        .and_then(|c| c.get(b"Perms").ok())
        .and_then(|o| o.as_reference().ok());

    if let Some(perms_id) = existing_perms_ref
        && let Some(Object::Dictionary(perms)) = doc.objects.get_mut(&perms_id)
    {
        perms.set("DocMDP", Object::Reference(sig_id));
    } else if let Ok(cat) = doc.catalog_mut() {
        let mut perms = match cat.get(b"Perms").ok() {
            Some(Object::Dictionary(d)) => d.clone(),
            _ => Dictionary::new(),
        };
        perms.set("DocMDP", Object::Reference(sig_id));
        cat.set("Perms", Object::Dictionary(perms));
    }

    Ok(locked_fields)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::test_util::*;
    use crate::pages::{literal, name};
    use lopdf::{Dictionary, EncryptionState, EncryptionVersion, Object, Permissions, StringFormat};

    #[test]
    fn clean_document_has_no_restrictions() {
        let doc = make_doc(&["hello"]);
        let r = inspect_security(&doc);
        assert!(!r.has_any_restrictions());
        assert!(r.can_print && r.can_modify && r.can_copy && r.can_annotate && r.can_fill_forms);
    }

    #[test]
    fn detects_and_strips_owner_password_encryption() {
        let mut doc = make_doc(&["secret"]);
        // Set a trailer /ID required by RC4/V2 encryption
        doc.trailer.set(
            "ID",
            Object::Array(vec![
                Object::String(b"0123456789abcdef".to_vec(), StringFormat::Hexadecimal),
                Object::String(b"0123456789abcdef".to_vec(), StringFormat::Hexadecimal),
            ]),
        );
        let state = EncryptionState::try_from(EncryptionVersion::V2 {
            document: &doc,
            key_length: 128,
            owner_password: "owner-secret",
            user_password: "",
            permissions: Permissions::PRINTABLE,
        })
        .unwrap();
        doc.encrypt(&state).unwrap();

        // Inspect while encrypted in memory
        let before = inspect_security(&doc);
        assert!(before.is_encrypted);
        assert!(before.has_owner_restrictions);
        assert!(before.can_print);
        assert!(!before.can_modify);
        assert!(!before.can_copy);
        assert!(before.encryption_algorithm.as_deref().unwrap().contains("RC4-128"));

        // Strip in place
        let strip = strip_all_restrictions(&mut doc).unwrap();
        assert!(strip.removed_encryption);
        let after = inspect_security(&doc);
        assert!(!after.is_encrypted);
        assert!(!after.has_any_restrictions());

        // Roundtrip save & reload stays unencrypted
        let reloaded = roundtrip(&mut doc);
        assert!(!reloaded.is_encrypted());
        assert!(!reloaded.was_encrypted());
    }

    #[test]
    fn detects_and_strips_perms_locks_field_mdp_and_readonly() {
        let mut doc = make_doc(&["contract"]);

        // Add /Perms with /DocMDP and /UR3
        let mut perms = Dictionary::new();
        perms.set("DocMDP", Object::Dictionary(Dictionary::new()));
        perms.set("UR3", Object::Dictionary(Dictionary::new()));
        let perms_id = doc.add_object(Object::Dictionary(perms));

        // Add signature field with /Lock and /V containing /Reference [/FieldMDP]
        let mut fmdp_ref = Dictionary::new();
        fmdp_ref.set("Type", name("SigRef"));
        fmdp_ref.set("TransformMethod", name("FieldMDP"));
        let mut sig_v = Dictionary::new();
        sig_v.set("Type", name("Sig"));
        sig_v.set("Contents", Object::String(vec![1, 2, 3], StringFormat::Hexadecimal));
        sig_v.set("Reference", Object::Array(vec![Object::Dictionary(fmdp_ref)]));
        let sig_v_id = doc.add_object(Object::Dictionary(sig_v));

        let mut lock_dict = Dictionary::new();
        lock_dict.set("Type", name("SigFieldLock"));
        lock_dict.set("Action", name("All"));

        let mut sig_field = Dictionary::new();
        sig_field.set("FT", name("Sig"));
        sig_field.set("T", literal("AuthorSig"));
        sig_field.set("V", Object::Reference(sig_v_id));
        sig_field.set("Lock", Object::Dictionary(lock_dict));
        sig_field.set("Ff", 1); // ReadOnly on signed field
        let sig_field_id = doc.add_object(Object::Dictionary(sig_field));

        // Add a ReadOnly text field
        let mut text_field = Dictionary::new();
        text_field.set("FT", name("Tx"));
        text_field.set("T", literal("FullName"));
        text_field.set("V", literal("Jane Doe"));
        text_field.set("Ff", 1); // ReadOnly
        let text_field_id = doc.add_object(Object::Dictionary(text_field));

        let mut acro = Dictionary::new();
        acro.set(
            "Fields",
            Object::Array(vec![
                Object::Reference(sig_field_id),
                Object::Reference(text_field_id),
            ]),
        );
        let acro_id = doc.add_object(Object::Dictionary(acro));

        let cat = doc.catalog_mut().unwrap();
        cat.set("Perms", Object::Reference(perms_id));
        cat.set("AcroForm", Object::Reference(acro_id));

        let report = inspect_security(&doc);
        assert!(report.has_doc_mdp_lock);
        assert!(report.has_usage_rights_drm);
        assert!(report.has_field_mdp_locks);
        assert_eq!(report.locked_signature_fields, vec!["AuthorSig".to_string()]);
        assert_eq!(report.readonly_form_fields, 2);

        let stripped = strip_all_restrictions(&mut doc).unwrap();
        assert!(stripped.removed_perms_dict);
        assert!(stripped.removed_doc_mdp);
        assert!(stripped.removed_usage_rights);
        assert_eq!(stripped.removed_lock_dicts, 1);
        assert_eq!(stripped.removed_field_mdp, 1);
        assert_eq!(stripped.unlocked_readonly_fields, 1); // only non-signed field

        let after = inspect_security(&doc);
        assert!(!after.has_doc_mdp_lock);
        assert!(!after.has_usage_rights_drm);
        assert!(!after.has_field_mdp_locks);
        assert!(after.locked_signature_fields.is_empty());
        // Signed sig still has its ReadOnly bit, text field is unlocked
        assert_eq!(after.readonly_form_fields, 1);
        let tf_ff = doc
            .get_dictionary(text_field_id)
            .unwrap()
            .get(b"Ff")
            .unwrap()
            .as_i64()
            .unwrap();
        assert_eq!(tf_ff & 1, 0);
    }
}
