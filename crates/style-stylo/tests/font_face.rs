//! @font-face rule parsing into FontFaceDecl records.

use style_core::StyleEngine;

#[test]
fn font_face_rules_parse() {
    let engine = style_stylo::StyloEngine::new(
        r#"@font-face {
            font-family: "ZZZTest";
            src: url("zzz.ttf"), local("DejaVu Sans");
            font-weight: 700;
            font-style: italic;
          }
          @font-face { font-family: Plain; src: url("plain.woff2"); }"#,
    );
    let faces = engine.font_faces();
    assert_eq!(faces.len(), 2, "{faces:?}");
    assert_eq!(faces[0].family, "ZZZTest");
    assert_eq!(faces[0].urls, vec!["zzz.ttf".to_string()]);
    assert_eq!(faces[0].local, vec!["DejaVu Sans".to_string()]);
    assert_eq!(faces[0].weight, Some((700, 700)));
    assert_eq!(faces[0].italic, Some(true));
    assert_eq!(faces[1].family, "Plain");
    assert_eq!(faces[1].weight, None);
}
