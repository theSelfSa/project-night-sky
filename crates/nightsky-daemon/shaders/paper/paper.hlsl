// The paper's own shaders (the desktop layer Project Night Sky draws every wallpaper
// on): a full-screen triangle, skwd-paper's built-in fade, and the matte that
// lets a live wallpaper under the paper show through its other effects.
// Compiled when Project Night Sky is built (build.rs), Shader Model 5.0.
//
// Each side is a texture of the screen's size; uv 0 is the top row. Pictures
// are premultiplied.

cbuffer Paper : register(b0) {
    // progress (linear, 0 to 1), unused x3
    float4 head;
};

Texture2D from_tex : register(t0);
Texture2D to_tex : register(t1);
SamplerState samp : register(s0);

struct V {
    float4 pos : SV_Position;
    float2 uv : TEXCOORD0;
};

V vs_main(uint id : SV_VertexID) {
    V o;
    float2 uv = float2((id << 1) & 2, id & 2);
    o.pos = float4(uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
    o.uv = uv;
    return o;
}

// skwd-paper's built-in fade: smoothstep of the linear progress.
float4 fade(V i) : SV_Target {
    float p = saturate(head.x);
    float t = p * p * (3.0 - 2.0 * p);
    return lerp(from_tex.SampleLevel(samp, i.uv, 0.0), to_tex.SampleLevel(samp, i.uv, 0.0), t);
}

// An effect drawn twice, its live side black (from_tex) and white (to_tex):
// what black leaves is the effect's own, and the difference is how far it
// shows the live side, so how see-through the paper is there.
float4 matte(V i) : SV_Target {
    float3 dark = from_tex.SampleLevel(samp, i.uv, 0.0).rgb;
    float3 light = to_tex.SampleLevel(samp, i.uv, 0.0).rgb;
    float a = 1.0 - saturate(dot(light - dark, 1.0 / 3.0));
    return float4(min(dark, a), a);
}
