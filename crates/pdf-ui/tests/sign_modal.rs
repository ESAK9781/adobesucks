//! Headless interaction test for the Sign modal.

use gpui::TestAppContext;
use pdf_sign::{CertificateInfo, CertificateSource};
use pdf_ui::state::{ModalKind, TextTarget, UiAction};
use pdf_ui::{LaunchOptions, AdobeSucksApp};
use std::sync::{Arc, Mutex};

fn fake_cert(cn: &str, source: CertificateSource) -> CertificateInfo {
    CertificateInfo {
        subject_cn: cn.into(),
        issuer_cn: "Test CA".into(),
        serial_hex: "01".into(),
        not_before: String::new(),
        not_after: String::new(),
        is_cac_or_smartcard: false,
        source,
    }
}

#[gpui::test]
fn sign_modal_select_cert_and_type_pin(cx: &mut TestAppContext) {
    let pdf = std::env::temp_dir().join(format!("sign_modal_{}.pdf", std::process::id()));
    std::fs::write(&pdf, pdf_engine::fixtures::make_simple_pdf("T", 1).unwrap()).unwrap();
    let opts = LaunchOptions { files: vec![pdf.clone()], background: true, ..Default::default() };
    let (app, cx) = cx.add_window_view(|window, cx| {
        AdobeSucksApp::new(opts, Arc::new(Mutex::new(Vec::new())), window, cx)
    });

    app.update_in(cx, |app, window, cx| {
        app.handle_action(
            UiAction::OpenModal(ModalKind::SignDocument {
                target_field: None,
                target_page: 0,
                target_rect: pdf_engine::PdfRect::new(0.0, 0.0, 10.0, 10.0),
            }),
            window,
            cx,
        );
        // Replace discovery results with deterministic entries, including a Keychain one.
        app.state.modal_form.discovered_certs = vec![
            fake_cert("Card A", CertificateSource::Pkcs12 { path: "/nonexistent.p12".into() }),
            fake_cert("Keychain B", CertificateSource::MacKeychain { identity_hash: "AB".repeat(20) }),
        ];
        app.state.modal_form.selected_cert_index = Some(0);
        // Selecting a Keychain identity is allowed.
        app.handle_action(UiAction::SelectCertificate(1), window, cx);
        assert_eq!(app.state.modal_form.selected_cert_index, Some(1));
        app.handle_action(UiAction::FocusText(Some(TextTarget::SignPassword)), window, cx);
    });
    cx.simulate_input("1234");
    app.read_with(cx, |app, _| {
        assert_eq!(app.state.modal_form.sign_password, "1234");
        assert_eq!(app.state.modal_form.selected_cert_index, Some(1));
        assert!(!app.state.modal_form.modal_busy);
    });
    let _ = std::fs::remove_file(pdf);
}
