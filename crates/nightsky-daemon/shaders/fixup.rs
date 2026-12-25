//! naga's HLSL, made fit for Direct3D 11 (Shader Model 5.0). Used by
//! build.rs and tested in the daemon; plain text work, no naga here.
//!
//! naga always writes samplers as a Direct3D 12 sampler heap indexed through a
//! per-group index buffer in `space255`, which SM 5.0 refuses ("space is only
//! supported for shader targets 5.1 and higher"). This turns each
//! `nagaSamplerHeap[nagaGroupNSamplerIndexArray[K]]` into a plain `SamplerState
//! nagaSamplerN_K : register(sK)`, drops the heap and index declarations, and
//! strips `, space0` from the other registers.

pub fn d3d11_fixup(hlsl: &str) -> String {
    let mut used: Vec<(u32, u32)> = Vec::new();
    let mut out = String::with_capacity(hlsl.len());
    for line in hlsl.lines() {
        let t = line.trim_start();
        if t.starts_with("SamplerState nagaSamplerHeap") || t.starts_with("SamplerComparisonState nagaComparisonSamplerHeap") || (t.starts_with("StructuredBuffer<uint> nagaGroup") && t.contains("SamplerIndexArray")) {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    let head = "nagaSamplerHeap[nagaGroup";
    let mut s = out;
    while let Some(at) = s.find(head) {
        let rest = &s[at + head.len()..];
        let Some(g_end) = rest.find("SamplerIndexArray[") else { break };
        let Ok(group) = rest[..g_end].parse::<u32>() else { break };
        let rest2 = &rest[g_end + "SamplerIndexArray[".len()..];
        let Some(k_end) = rest2.find("]]") else { break };
        let Ok(k) = rest2[..k_end].trim().parse::<u32>() else { break };
        let total = head.len() + g_end + "SamplerIndexArray[".len() + k_end + 2;
        s.replace_range(at..at + total, &format!("nagaSampler{group}_{k}"));
        if !used.contains(&(group, k)) {
            used.push((group, k));
        }
    }
    let decls: String = used.iter().map(|(g, k)| format!("SamplerState nagaSampler{g}_{k} : register(s{k});\n")).collect();
    let s = s.replace(", space0)", ")");
    format!("{decls}{s}")
}
