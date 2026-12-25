// The shaders: the Genie's rows and the Dissolve's specks (worked out
// as `dust.rs` has it), one pixel shader that rounds the picture's
// corners as Windows does, and a soft shadow under the picture.
cbuffer Frame : register(b0) {
    float2 target; float opacity; float progress;
    float2 picture; float corner; float dust;
    float4 place;
    float2 sweep; uint cols; uint seed;
    float2 drift; uint rows; float pad;
    float4 look;
};
cbuffer Rows : register(b1) { float4 lines[96]; };
Texture2D pic : register(t0);
SamplerState smp : register(s0);

struct V { float4 pos : SV_Position; float2 uv : TEXCOORD0; float shows : TEXCOORD1; };

static const float2 QUAD[6] = { float2(0, 0), float2(1, 0), float2(0, 1), float2(0, 1), float2(1, 0), float2(1, 1) };

float4 to_clip(float2 px) { return float4(px.x / target.x * 2 - 1, 1 - px.y / target.y * 2, 0, 1); }

V genie_vs(uint id : SV_VertexID) {
    float2 q = QUAD[id % 6];
    uint r = id / 6 + (uint)q.y;
    float4 ends = lines[r * 2];
    float4 uvs = lines[r * 2 + 1];
    V o;
    o.pos = to_clip(q.x < 0.5 ? ends.xy : ends.zw);
    o.uv = q.x < 0.5 ? uvs.xy : uvs.zw;
    o.shows = opacity;
    return o;
}

uint hash(uint x) { x ^= x >> 16; x *= 0x7feb352du; x ^= x >> 15; x *= 0x846ca68bu; x ^= x >> 16; return x; }
float share(uint x) { return float(hash(x)) * (1.0 / 4294967296.0); }

// Shards: each cell two triangles, each thrown out from the middle on its
// own line, spinning, and falling as it goes; they fade over the last part.
V shard_vs(uint id, uint i) {
    uint cell = i / 2;
    uint half = i % 2;
    uint bx = cell % cols;
    uint by = cell / cols;
    float2 block = float2(bx, by) * dust;
    float2 bsize = min(float2(dust, dust), picture - block);
    // The other triangle's corners fold onto one point: nothing drawn.
    uint k = id / 3 == half ? id : half * 3;
    float2 c = QUAD[k];
    float2 tri = half == 0 ? (QUAD[0] + QUAD[1] + QUAD[2]) / 3 : (QUAD[3] + QUAD[4] + QUAD[5]) / 3;
    float2 scr = place.zw / picture;
    float2 centre = place.xy + (block + tri * bsize) * scr;
    float2 corner = (c - tri) * bsize * scr;
    uint n = i * 5 + seed;
    float t = saturate((progress - share(n) * 0.15) / 0.85);
    float2 from_mid = (block + tri * bsize) / picture - 0.5;
    float2 way = normalize(from_mid + (float2(share(n + 1), share(n + 2)) - 0.5) * 0.7 + 1e-4);
    float speed = (0.25 + 0.55 * share(n + 3)) * length(place.zw) * 0.45;
    float turn = (share(n + 4) - 0.5) * 9.0 * t;
    float2x2 spin = float2x2(cos(turn), -sin(turn), sin(turn), cos(turn));
    float2 px = centre + way * speed * t + float2(0, drift.y * t * t) + mul(spin, corner);
    V o;
    o.pos = to_clip(px);
    o.uv = (block + c * bsize) / picture;
    o.shows = (1 - smoothstep(0.55, 1.0, t)) * opacity;
    return o;
}

V dust_vs(uint id : SV_VertexID, uint i : SV_InstanceID) {
    if (look.x > 0.5) return shard_vs(id, i);
    uint bx = i % cols;
    uint by = i / cols;
    float2 uvc = (float2(bx, by) + 0.5) / float2(cols, rows);
    float reach = max(abs(sweep.x) + abs(sweep.y), 1e-6) * 0.5;
    float along = saturate(dot(uvc - 0.5, sweep) / reach * 0.5 + 0.5);
    float start = along * 0.55 + share(i * 3 + seed) * 0.13;
    float q = saturate((progress - start) / 0.3);
    float gone = q * q;
    float size = 1 - q * 0.7;
    float2 wander = float2(share(i * 3 + seed + 1) - 0.5, share(i * 3 + seed + 2) - 0.5);
    float2 block = float2(bx, by) * dust;
    float2 bsize = min(float2(dust, dust), picture - block);
    float2 c = QUAD[id];
    float2 p = block + bsize * 0.5 + (c - 0.5) * bsize * size;
    float2 px = place.xy + p / picture * place.zw + (drift + wander * length(drift) * 0.9) * gone;
    V o;
    o.pos = to_clip(px);
    o.uv = (block + c * bsize) / picture;
    o.shows = (1 - q) * opacity;
    return o;
}

// The shadow: the shape's rows (each its left and right ends, top to
// bottom), blurred. Each row is widened by the blur's reach on both sides,
// and one more row goes on before the first and after the last; each
// point knows how far across its row it is (x, of the row's width w) and
// how far along the rows (s, of their whole length). The shadow there is
// the blurred row times the blurred length: a Gaussian blur of the shape,
// near enough, that bends with it.
cbuffer Shade : register(b2) { float4 shade; float4 edges[48]; };
struct S { float4 pos : SV_Position; float4 d : TEXCOORD0; };

// The normal curve's share below z (tanh overflows far out, so clamped).
float cdf(float z) { z = clamp(z, -4, 4); return 0.5 + 0.5 * tanh(0.7978845608 * (z + 0.044715 * z * z * z)); }
float2 mid(uint k) { return (edges[k].xy + edges[k].zw) * 0.5; }

S shadow_vs(uint id : SV_VertexID) {
    uint n = (uint)shade.w;
    float reach = shade.x * 3;
    float2 q = QUAD[id % 6];
    uint quad = id / 6;
    uint j = quad / 3 + (uint)q.y;
    uint col = quad % 3 + (uint)q.x;
    uint k = (uint)clamp((int)j - 1, 0, (int)n - 1);
    float s = 0;
    float total = 0;
    for (uint i = 1; i < n; i++) {
        float step = length(mid(i) - mid(i - 1));
        total += step;
        if (i <= k) s += step;
    }
    float2 way = j == 0 ? mid(1) - mid(0) : mid(n - 1) - mid(n - 2);
    way = length(way) > 1e-3 ? normalize(way) : float2(0, 1);
    float2 l = edges[k].xy;
    float2 r = edges[k].zw;
    float w = length(r - l);
    float2 across = w > 1e-3 ? (r - l) / w : float2(way.y, -way.x);
    float2 p = col < 2 ? l : r;
    float x = col == 0 ? -reach : col == 1 ? 0 : col == 2 ? w : w + reach;
    p += across * (col == 0 ? -reach : col == 3 ? reach : 0);
    if (j == 0) { p -= way * reach; s = -reach; }
    if (j == n + 1) { p += way * reach; s = total + reach; }
    p.y += shade.z;
    S o;
    o.pos = to_clip(p);
    o.d = float4(x, w, s, total);
    return o;
}

float4 shadow_ps(S v) : SV_Target {
    float b = shade.x;
    float a = (cdf(v.d.x / b) - cdf((v.d.x - v.d.y) / b)) * (cdf(v.d.z / b) - cdf((v.d.z - v.d.w) / b)) * shade.y;
    return float4(0, 0, 0, a);
}

float4 ps(V v) : SV_Target {
    float3 c = lerp(pic.Sample(smp, v.uv).rgb, float3(1, 1, 1), look.y);
    float2 p = v.uv * picture;
    float2 h = picture * 0.5;
    float2 d = abs(p - h) - (h - corner);
    // Negative inside: a square picture (no corner) is whole, not half.
    float outside = length(max(d, 0)) + min(max(d.x, d.y), 0) - corner;
    float a = v.shows * saturate(0.5 - outside);
    return float4(c * a, a);
}
