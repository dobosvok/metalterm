// Glyph decay: a deleted character breaks into fragments and falls.
// 1:1 HLSL SM 5.0 port of `shaders/decay.metal`.

struct Particle {
    float2 origin;        // device pixels at birth
    float2 velocity;      // device pixels per second at birth
    uint   birthMs;
    float  life;          // seconds of life at birth
    uint   glyph;         // glyph-table index; 0 marks an untextured fragment
    uint   effect;        // mode:8, piece:8, seed or 8.8 fragment size:16
    float4 colour;        // deleted cell's original foreground, linear RGBA
};

struct GlyphEntry {
    float2 offset;
    float2 size;
    float2 uv;
    float2 uvSize;
};

StructuredBuffer<Particle>   parts  : register(t0);
StructuredBuffer<GlyphEntry> glyphs : register(t1);

cbuffer DecayUniforms : register(b0) {
    float2 viewport;      // device pixels
    uint   timeMs;        // ms since the renderer epoch
    float  intensity;
    uint   enabled;
    float  gravity;
    float  feedShift;     // device pixels the feed has moved since the pool's epoch
    uint   _pad;
    float4 accent;
    float4 dim;
};

Texture2D<float>  atlas       : register(t2);
Texture2D<float4> colourTex   : register(t3);
SamplerState      linearClamp : register(s0);

static const float DECAY_LIFE_RATE = 1.45f;

#define DM_IRIS      1u
#define DM_UNDERTOW  2u
#define DM_ECHO      3u
#define DM_BLEED     4u
#define DM_UNRAVEL   5u
#define DM_RECEDE    6u
#define DM_SUBLIME   7u
#define DM_REVERSE   8u
#define DM_SWEEP     9u
#define DM_DRAIN     10u
#define DM_DISSOLVE  11u
#define DM_SHATTER   12u
#define DM_COLLAPSE  13u
#define DM_GRAVITY   14u

struct DecayOut {
    float4 position : SV_Position;
    float2 uv       : TEXCOORD0;
    float2 local    : TEXCOORD1;
    float  alpha    : TEXCOORD2;
    nointerpolation uint textured : TEXCOORD3;
    nointerpolation float isColour : TEXCOORD4;
    float4 colour   : COLOR0;
    float  soften   : TEXCOORD5;
    float  mode     : TEXCOORD6;
    float  progress : TEXCOORD7;
};

DecayOut decayOffscreen() {
    DecayOut outVert;
    outVert.position = float4(0.0f, 0.0f, 2.0f, 1.0f);
    outVert.uv = float2(0.0f, 0.0f);
    outVert.local = float2(0.0f, 0.0f);
    outVert.alpha = 0.0f;
    outVert.textured = 0u;
    outVert.isColour = 0.0f;
    outVert.colour = float4(0.0f, 0.0f, 0.0f, 0.0f);
    outVert.soften = 0.0f;
    outVert.mode = 0.0f;
    outVert.progress = 0.0f;
    return outVert;
}

DecayOut decay_vertex(uint vid : SV_VertexID, uint iid : SV_InstanceID) {
    Particle p = parts[iid];

    if (enabled == 0u || p.life <= 0.0f) {
        return decayOffscreen();
    }

    float t = float(timeMs - p.birthMs) * 0.001f;
    float life = p.life - DECAY_LIFE_RATE * t;
    if (t < 0.0f || life <= 0.0f) {
        return decayOffscreen();
    }

    float2 corner = float2(float(vid & 1u), float((vid >> 1u) & 1u));
    uint mode = p.effect & 0xffu;
    uint piece = (p.effect >> 8u) & 0xffu;
    uint payload = p.effect >> 16u;
    float seed = float(payload) / 65535.0f;
    float duration = p.life / DECAY_LIFE_RATE;
    float q = saturate(t / max(duration, 0.001f));
    float deviceScale = gravity / 52.0f;

    uint glyphIndex = p.glyph & 0x00ffffffu;
    float isColour = ((p.glyph & 0x01000000u) != 0u) ? 1.0f : 0.0f;
    float pFeedShift = ((p.glyph & 0x80000000u) != 0u) ? 0.0f : feedShift;
    float2 pos = p.origin + float2(0.0f, pFeedShift);
    float2 quad = float2(0.0f, 0.0f);
    float2 uvOrigin = float2(0.0f, 0.0f);
    float2 uvSize = float2(0.0f, 0.0f);
    float alpha = 1.0f;
    float4 colour = p.colour;
    float soften = 0.0f;
    bool textured = (glyphIndex != 0u);

    if (mode == DM_SHATTER) {
        pos += p.velocity * t + float2(0.0f, 0.5f * gravity * t * t);
        if (textured) {
            GlyphEntry g = glyphs[glyphIndex];
            quad = g.size;
            pos += g.offset;
            uvOrigin = g.uv;
            uvSize = g.uvSize;
        } else {
            float sz = float(payload) / 256.0f;
            quad = float2(sz, sz);
        }
        alpha = life * life;
    } else if (!textured) {
        float2 cell = p.velocity;
        if (mode == DM_IRIS) {
            float dotSz = 2.4f * deviceScale;
            pos += float2(cell.x * 0.5f - dotSz * 0.5f, -cell.y * 0.4f - dotSz * 0.5f);
            quad = float2(dotSz, dotSz);
            alpha = (q < 0.5f) ? 0.0f : (1.0f - (q - 0.5f) / 0.5f) * 0.95f;
        } else {
            float k = float(piece - 7u);
            float phase = frac(seed * 13.7f + k * 0.31f);
            float dust = 1.4f * deviceScale;
            pos += float2(phase * cell.x, -cell.y * 0.4f - q * q * 17.0f * deviceScale - k * 2.5f * deviceScale);
            quad = float2(dust, dust);
            alpha = (1.0f - q) * 0.65f;
        }
        colour = accent;
    } else {
        GlyphEntry g = glyphs[glyphIndex];
        pos += g.offset;
        quad = g.size;
        uvOrigin = g.uv;
        uvSize = g.uvSize;

        if (mode == DM_UNDERTOW) {
            float inv = 1.0f - q;
            float e = 1.0f - inv * inv * inv;
            float2 sc = float2(max(0.04f, 1.0f - e * 0.96f), 1.0f + e * 0.20f);
            pos.y -= quad.y * (sc.y - 1.0f) * 0.5f;
            quad *= sc;
            alpha = 1.0f - q * q;
            colour = lerp(p.colour, accent, min(1.0f, q * 1.6f));
        } else if (mode == DM_BLEED) {
            alpha = (1.0f - q) * (1.0f - q);
            pos.y -= q * 1.2f * deviceScale;
            colour = lerp(p.colour, accent, q);
        } else if (mode == DM_UNRAVEL) {
            float bands = 6.0f;
            float band = float(piece);
            float bandSeed = frac(seed * 97.0f + band * 0.31f);
            float bq = saturate((q - bandSeed * 0.22f) / (1.0f - bandSeed * 0.22f));
            float bandH = quad.y / bands;
            pos.y += band * bandH + (band - 3.0f) * bq * 0.5f * deviceScale;
            quad.y = bandH;
            uvOrigin.y += uvSize.y * band / bands;
            uvSize.y /= bands;
            pos.x += ((piece & 1u) == 0u ? -1.0f : 1.0f)
                * bq * bq * (11.0f + bandSeed * 14.0f) * deviceScale;
            alpha = (1.0f - bq) * (1.0f - bq);
            colour = lerp(p.colour, dim, bq * 0.7f);
        } else if (mode == DM_IRIS) {
            float a = saturate(q / 0.62f);
            float b = saturate((q - 0.48f) / 0.52f);
            float2 sc = float2(1.0f - b * 0.95f, 1.0f - a * 0.93f);
            pos += quad * (1.0f - sc) * 0.5f;
            quad *= sc;
            alpha = 1.0f - q * 0.30f;
        } else if (mode == DM_RECEDE) {
            float e = q * q;
            float sc = 1.0f - e * 0.5f;
            pos += quad * (1.0f - sc) * 0.5f;
            quad *= sc;
            alpha = (1.0f - q) * (1.0f - q * 0.4f);
            colour = lerp(p.colour, dim, q);
            soften = e * 2.6f;
        } else if (mode == DM_ECHO) {
            float k = float(piece);
            float eq = saturate((q - k * 0.13f) / (1.0f - k * 0.13f));
            float shift = -(1.0f - (1.0f - eq) * (1.0f - eq)) * 7.0f * deviceScale;
            pos.x += shift * (1.0f - k * 0.24f);
            alpha = (1.0f - eq) * ((piece == 0u) ? 1.0f : 0.30f);
            colour = (piece == 0u) ? p.colour : accent;
        } else if (mode == DM_SUBLIME) {
            float bands = 7.0f;
            float band = float(piece);
            float bq = saturate((q - (band / bands) * 0.42f) / 0.56f);
            float bandH = quad.y / bands;
            pos.y += band * bandH - bq * bq * 10.0f * deviceScale;
            pos.x += sin(t / 0.190f + band * 1.7f) * bq * 1.3f * deviceScale;
            quad.y = bandH;
            uvOrigin.y += uvSize.y * band / bands;
            uvSize.y /= bands;
            float rem = 1.0f - bq;
            alpha = (rem > 0.0f) ? pow(rem, 1.6f) : 0.0f;
            colour = lerp(p.colour, accent, bq * 0.5f);
        } else if (mode == DM_REVERSE) {
            float sc = 1.0f - q * 0.22f;
            pos += quad * (1.0f - sc) * 0.5f;
            quad *= sc;
            alpha = (1.0f - q) * (1.0f - q);
            colour = lerp(p.colour, dim, q);
        } else if (mode == DM_SWEEP) {
            float keep = 1.0f - q;
            quad.x *= keep;
            uvSize.x *= keep;
            alpha = keep;
            colour = (q > 0.55f) ? accent : p.colour;
        } else if (mode == DM_DRAIN) {
            float cut = q * quad.y;
            pos.y += cut;
            quad.y -= cut;
            uvOrigin.y += uvSize.y * q;
            uvSize.y *= 1.0f - q;
            alpha = 1.0f - q;
        } else if (mode == DM_DISSOLVE) {
            alpha = (1.0f - q) * (1.0f - q);
        } else if (mode == DM_COLLAPSE) {
            float keep = 1.0f - q;
            pos.y += quad.y * q * 0.5f;
            quad.y *= keep;
            alpha = 1.0f - 0.85f * q;
        } else if (mode == DM_GRAVITY) {
            pos.y += q * q * 150.0f * deviceScale;
            pos.x += (seed - 0.5f) * 9.0f * q * deviceScale;
            alpha = 1.0f - q * q;
        }
    }

    float2 v = pos + corner * quad;
    DecayOut outVert;
    outVert.position = float4(v.x / viewport.x * 2.0f - 1.0f,
                              1.0f - v.y / viewport.y * 2.0f,
                              0.0f, 1.0f);
    outVert.uv = uvOrigin + corner * uvSize;
    outVert.local = corner;
    outVert.textured = textured ? 1u : 0u;
    outVert.isColour = isColour;
    outVert.alpha = alpha * min(1.4f, intensity);
    outVert.colour = colour;
    outVert.soften = soften;
    outVert.mode = float(mode);
    outVert.progress = q;
    return outVert;
}

float4 decay_fragment(DecayOut input) : SV_Target {
    if (input.textured != 0u && input.isColour > 0.5f) {
        float4 c = colourTex.SampleLevel(linearClamp, input.uv, 0.0f);
        float m = 1.0f;
        if (input.mode == float(DM_DISSOLVE)) {
            float2 cell = floor(input.local * 13.0f);
            float noise = frac(sin(dot(cell, float2(12.9898f, 78.233f))) * 43758.5453f);
            m = smoothstep(input.progress - 0.12f, input.progress + 0.08f, noise);
        }
        return c * saturate(input.alpha * m);
    }
    float cov = 1.0f;
    if (input.textured != 0u) {
        cov = atlas.SampleLevel(linearClamp, input.uv, 0.0f);
        if (input.soften > 0.0f) {
            uint aw = 1u;
            uint ah = 1u;
            atlas.GetDimensions(aw, ah);
            float2 px = float2(1.0f / float(max(aw, 1u)), 1.0f / float(max(ah, 1u)));
            float2 d = px * input.soften;
            cov = (cov * 2.0f
                + atlas.SampleLevel(linearClamp, input.uv + float2(d.x, 0.0f), 0.0f)
                + atlas.SampleLevel(linearClamp, input.uv - float2(d.x, 0.0f), 0.0f)
                + atlas.SampleLevel(linearClamp, input.uv + float2(0.0f, d.y), 0.0f)
                + atlas.SampleLevel(linearClamp, input.uv - float2(0.0f, d.y), 0.0f)) / 6.0f;
        }
    }
    if (input.mode == float(DM_DISSOLVE)) {
        float2 cell = floor(input.local * 13.0f);
        float noise = frac(sin(dot(cell, float2(12.9898f, 78.233f))) * 43758.5453f);
        cov *= smoothstep(input.progress - 0.12f, input.progress + 0.08f, noise);
    }
    float a = saturate(cov * input.alpha);
    return float4(input.colour.rgb * a, a);
}
