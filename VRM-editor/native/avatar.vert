#version 330 core
layout(location=0) in vec3 position;
layout(location=1) in vec3 normal;
layout(location=2) in vec2 uv;
layout(location=3) in vec4 joints;
layout(location=4) in vec4 weights;
layout(location=5) in vec4 color;
layout(location=6) in float armWeight;
uniform mat4 projection, model, shadowMatrix;
uniform bool depthPass;
uniform sampler2D bones;
uniform float snap, affine, ambient, diffuse;
out vec3 uvw;
out vec4 vertexColor;
out float light;
out float arm;
out vec3 worldPosition, worldNormal;
mat4 joint(float j) {
    return mat4(texelFetch(bones,ivec2(0,int(j)),0),texelFetch(bones,ivec2(1,int(j)),0),
                texelFetch(bones,ivec2(2,int(j)),0),texelFetch(bones,ivec2(3,int(j)),0));
}
void main() {
    mat4 skin=mat4(1);
    if(dot(weights,vec4(1))>0.001) skin=joint(joints.x)*weights.x+joint(joints.y)*weights.y+joint(joints.z)*weights.z+joint(joints.w)*weights.w;
    mat4 world=model*skin;
    worldPosition=(world*vec4(position,1)).xyz;
    mat3 linear=mat3(world);
    worldNormal=abs(determinant(linear))>1e-8 ? transpose(inverse(linear))*normal : linear*normal;
    vec4 p=projection*world*vec4(position,1);
    if(snap>0. && p.w>0.) p.xy=floor(p.xy/p.w*snap+0.5)/snap*p.w;
    gl_Position=depthPass ? shadowMatrix*vec4(worldPosition,1.) : p;
    float w=mix(1.,p.w,affine);
    uvw=vec3(uv*w,w);
    light=ambient+diffuse*max(dot(normalize(mat3(world)*normal),normalize(vec3(0.5,1,1))),0.);
    vertexColor=color;
    arm=armWeight;
}
