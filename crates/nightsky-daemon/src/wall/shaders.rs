//! The transitions' compiled shaders (made by build.rs from `shaders/wall`).

/// One transition's pixel shader. Its GLSL is what Settings' preview
/// has in `wall-shaders.json`, which a test holds to this.
pub struct Shader {
    pub id: &'static str,
    pub ps: &'static [u8],
    #[cfg(test)]
    pub glsl: &'static str,
}

include!(concat!(env!("OUT_DIR"), "/wall_shaders.rs"));

pub fn find(id: &str) -> Option<&'static Shader> {
    ALL.iter().find(|s| s.id == id)
}

#[cfg(test)]
mod tests {
    #[path = "../../../../shaders/fixup.rs"]
    mod fixup;

    #[test]
    fn the_fixup_leaves_nothing_direct3d_11_refuses() {
        let naga_like = "SamplerState nagaSamplerHeap[2048]: register(s0, space0);\n\
            StructuredBuffer<uint> nagaGroup0SamplerIndexArray : register(t0, space255);\n\
            cbuffer u : register(b0, space0) { float4 head; }\n\
            Texture2D<float4> from_tex : register(t2, space0);\n\
            float4 f(float2 uv) { return from_tex.SampleLevel(nagaSamplerHeap[nagaGroup0SamplerIndexArray[1]], uv, 0.0) + from_tex.SampleLevel(nagaSamplerHeap[nagaGroup0SamplerIndexArray[1]], uv, 0.0); }\n";
        let out = fixup::d3d11_fixup(naga_like);
        assert!(!out.contains("space"), "{out}");
        assert!(!out.contains("nagaSamplerHeap"), "{out}");
        assert_eq!(out.matches("register(s1)").count(), 1, "{out}");
        assert_eq!(out.matches("nagaSampler0_1").count(), 3, "{out}");
    }

    #[test]
    fn every_shader_is_built_and_named() {
        assert!(!super::VS.is_empty());
        for s in super::ALL {
            assert!(nightsky_theme::WallTransition::parse(s.id).is_some(), "{} isn't a transition", s.id);
            // DXBC: Direct3D 11 bytecode.
            assert_eq!(&s.ps[..4], b"DXBC", "{}", s.id);
            assert!(s.glsl.contains("#version 300 es"), "{}", s.id);
        }
    }

    /// Settings plays the same shaders from its own copy, so it needs no Rust
    /// to build. `UPDATE_SHADERS=1` writes it after a shader changes.
    #[test]
    fn settings_has_the_shaders_as_built() {
        let copy = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/settings/src/wall-shaders.json");
        if std::env::var_os("UPDATE_SHADERS").is_some() {
            std::fs::write(&copy, super::SETTINGS_JSON).unwrap();
        }
        let have = std::fs::read_to_string(&copy).unwrap_or_default().replace("\r\n", "\n");
        assert!(have == super::SETTINGS_JSON, "apps/settings/src/wall-shaders.json is out of date: run the tests with UPDATE_SHADERS=1");
        let parsed: serde_json::Value = serde_json::from_str(&have).unwrap();
        assert!(parsed[""].as_str().is_some_and(|v| v.contains("gl_VertexID")), "the vertex shader is under \"\"");
        assert_eq!(parsed.as_object().unwrap().len(), super::ALL.len() + 1);
    }

    /// Settings names the transitions and picker styles as themes do.
    #[test]
    fn settings_names_every_transition_and_picker() {
        let model = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/settings/src/model.ts")).unwrap();
        let list = |name: &str| -> Vec<String> {
            let line = model.lines().find(|l| l.starts_with(&format!("export const {name} = ["))).unwrap_or_else(|| panic!("{name} in model.ts"));
            line.split('\'').skip(1).step_by(2).map(str::to_string).collect()
        };
        let transitions: Vec<String> = nightsky_theme::WallTransition::ALL.iter().map(|t| t.id().to_string()).collect();
        let pickers: Vec<String> = nightsky_theme::WallPicker::ALL.iter().map(|p| p.id().to_string()).collect();
        assert_eq!(list("WALL_TRANSITIONS"), transitions);
        assert_eq!(list("WALL_PICKERS"), pickers);
    }
}
