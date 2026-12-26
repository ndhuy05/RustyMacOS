// Everything is in pixels of the screen. `area` is what gets painted, `box` the glass (left, top,
// width, height).
cbuffer Numbers : register(b0) {
    float4 area;
    float4 box;
    float2 size;
    float radius;
    float bezel;
    float pull;
    float blur;
    float tone;
};
static const float vivid = 1.25;
Texture2D now : register(t0);
Texture2D was : register(t1);
SamplerState smooth : register(s0);

float4 corner(uint i : SV_VertexID) : SV_Position {
    float2 p = area.xy + area.zw * float2(i & 1, i >> 1);
    return float4(p / size * float2(2, -2) + float2(-1, 1), 0, 1);
}

// Leaves over only the pixels that are not what they were, to be counted.
void differ(float4 p : SV_Position) {
    float3 d = abs(now.Load(int3(p.xy, 0)).rgb - was.Load(int3(p.xy, 0)).rgb);
    clip(max(d.r, max(d.g, d.b)) - 0.002);
}

float edge(float2 p) {
    float2 q = abs(p - box.xy - box.zw / 2) - box.zw / 2 + radius;
    return min(max(q.x, q.y), 0) + length(max(q, 0)) - radius;
}

float4 lens(float4 p : SV_Position) : SV_Target {
    // Without a spare part around it, it must not reach beyond its round corners.
    clip(area.x < box.x ? 1 : 0.5 - edge(p.xy));
    float2 slope = float2(edge(p.xy + float2(0.5, 0)) - edge(p.xy - float2(0.5, 0)), edge(p.xy + float2(0, 0.5)) - edge(p.xy - float2(0, 0.5)));
    float2 out_ = slope / max(length(slope), 0.001);
    float t = saturate(1 + edge(p.xy) / bezel);
    // The rim is round like a quarter of a circle, so it bends hardest at its very edge.
    float2 at = p.xy - out_ * pull * (1 - sqrt(1 - t * t));
    // A spiral of points is a soft blur already; the smaller pictures fill the gaps between them.
    float level = max(log2(blur) - 0.5, 0);
    float3 c = 0;
    float all = 0;
    for (int i = 0; i < 24; i++) {
        float r = sqrt((i + 0.5) / 24) * 2;
        float w = exp(-r * r / 2);
        float turn = i * 2.399963;
        c += w * now.SampleLevel(smooth, (at + float2(cos(turn), sin(turn)) * r * blur) / size, level).rgb;
        all += w;
    }
    c /= all;
    const float3 weigh = float3(0.2126, 0.7152, 0.0722);
    c = saturate(lerp(dot(c, weigh), c, vivid));
    float3 far = tone < 0 ? 1 - c : c;
    // Up to about that much light everything stays as it is; whatever has more is held there.
    float q = dot(far * far, weigh) / abs(tone);
    far *= pow(1 + q * q * q * q, -0.125);
    c = tone < 0 ? 1 - far : far;
    // The rim gathers light and keeps the colour of what is there: a soft glow, and a fine line where
    // the edge faces up or down.
    float d = -edge(p.xy);
    float fine = saturate(d + 0.5) * exp(-max(d - 0.5, 0) / 1.2);
    float glow = (tone < 0 ? 0.06 : 0.3) * t * t * t * abs(dot(out_, float2(0.6, 0.8)));
    c += (glow + 0.7 * fine * lerp(0.15, 1, out_.y * out_.y)) * (0.1 + 0.9 * c);
    return float4(saturate(c), 1);
}
