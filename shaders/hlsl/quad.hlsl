// Solid instanced quad. 1:1 HLSL SM 5.0 port of `shaders/quad.metal`.

struct QuadInstance {
    float2 origin;    // points, grid space, y-down
    float2 size;      // points
    float4 color;     // straight alpha; premultiplied in the fragment stage
};

StructuredBuffer<QuadInstance> quads : register(t0);

cbuffer QuadUniforms : register(b0) {
    float2 viewport;  // points
    float2 _pad;
};

struct QuadOut {
    float4 position : SV_Position;
    float4 color    : COLOR0;
};

QuadOut quad_vertex(uint vid : SV_VertexID, uint iid : SV_InstanceID) {
    QuadInstance q = quads[iid];

    if (q.size.x <= 0.0f || q.size.y <= 0.0f) {
        QuadOut outVert;
        outVert.position = float4(0.0f, 0.0f, 2.0f, 1.0f);
        outVert.color = float4(0.0f, 0.0f, 0.0f, 0.0f);
        return outVert;
    }

    float2 corner = float2(float(vid & 1u), float((vid >> 1u) & 1u));
    float2 p = q.origin + corner * q.size;

    QuadOut outVert;
    outVert.position = float4(p.x / viewport.x * 2.0f - 1.0f,
                              1.0f - p.y / viewport.y * 2.0f,
                              0.0f, 1.0f);
    outVert.color = q.color;
    return outVert;
}

float4 quad_fragment(QuadOut input) : SV_Target {
    return float4(input.color.rgb * input.color.a, input.color.a);
}
