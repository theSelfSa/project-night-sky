use super::*;

#[test]
fn ids_go_both_ways() {
    for d in Design::ALL {
        assert_eq!(Design::of_id(d.id()), Some(d));
        assert_eq!(d.name().to_lowercase(), d.id());
    }
    assert_eq!(Design::of_id("nothing"), None);
}

#[test]
fn themes_have_their_designs() {
    assert_eq!(Design::for_theme("graphite", true), Design::Dial);
    assert_eq!(Design::for_theme("sepia", true), Design::Depth);
    assert_eq!(Design::for_theme("sepia", false), Design::Quiet);
}

/// The picture behind the PIN page is its own scene in the dark, whichever
/// design it is: seven once ended on plain black, which looked broken. And it's
/// never so light that Windows' white words are lost on it.
#[test]
fn every_design_leaves_a_picture() {
    for d in Design::ALL {
        let p = still(d, (640, 400), &Layers::default()).unwrap();
        let light: Vec<f32> = p.bgra.chunks_exact(4).map(|c| (0.114 * c[0] as f32 + 0.587 * c[1] as f32 + 0.299 * c[2] as f32) / 255.0).collect();
        let mean = light.iter().sum::<f32>() / light.len() as f32;
        let spread = (light.iter().map(|l| (l - mean).powi(2)).sum::<f32>() / light.len() as f32).sqrt();
        println!("{}: {mean:.3} light, {spread:.3} apart", d.id());
        assert!(mean > 0.03 && spread > 0.02, "{} leaves next to nothing: {mean:.3} light, {spread:.3} apart", d.id());
        assert!(mean < 0.25, "{} is too light for white words: {mean:.3}", d.id());
    }
}
