#version 330 core
in vec3 uvw;
in vec4 vertexColor;
in float light;
in float arm;
in vec3 worldPosition, worldNormal;
layout(location=0) out vec4 pixel;
layout(location=1) out uint objectId;
uniform uint pickId;
uniform sampler2D albedo;
uniform vec4 factor, tint;
uniform vec4 armOcclusion;
uniform float bits, dither, cutoff, texels, useColor;
uniform int view;
uniform int materialMode;
uniform bool character;
uniform vec3 shadeColor;
uniform float ambient;
uniform int sceneLightCount;
// Matches project::MAX_LIGHTS.
uniform vec4 lightPositions[32], lightColors[32];
uniform vec4 lightConeRows[96];
const float bayer[16]=float[](0.,8.,2.,10.,12.,4.,14.,6.,3.,11.,1.,9.,15.,7.,13.,5.);
uniform float engineTime;
/* EFFECT_FUNCTIONS */
uniform bool depthPass;
uniform mat4 shadowMatrix;
uniform sampler2D shadowMap;
uniform int shadowLight;

// Weighted depth comparisons keep the penumbra stable during motion.
float visibility(float cosine){
    vec4 clip=shadowMatrix*vec4(worldPosition,1.);
    if(clip.w<=0.)return 1.;
    vec3 q=clip.xyz/clip.w*0.5+0.5;
    if(any(lessThan(q,vec3(0))) || any(greaterThanEqual(q,vec3(1))))return 1.;
    ivec2 size=textureSize(shadowMap,0);
    vec2 pos=q.xy*vec2(size)-0.5;
    ivec2 center=ivec2(floor(pos+0.5));
    float bias=(0.45+1.6*(1.-cosine))*0.06/clip.w/float(size.x);
    float blocked=0., total=0.;
    for(int y=-2;y<=2;y++)for(int x=-2;x<=2;x++){
        ivec2 at=center+ivec2(x,y);
        vec2 delta=vec2(at)-pos;
        float weight=max(0.,2.5-abs(delta.x))*max(0.,2.5-abs(delta.y));
        float depth=texelFetch(shadowMap,clamp(at,ivec2(0),size-1),0).r;
        blocked+=weight*step(depth,q.z-bias);
        total+=weight;
    }
    return 1.-0.82*blocked/total;
}
vec3 toonColor(vec3 rgb){
    // Work in the same display space as the avatar textures.
    float luma=dot(rgb,vec3(0.2126,0.7152,0.0722));
    vec3 color=max(mix(vec3(luma),rgb,1.27),vec3(0));
    // Anchor black and white, with a steeper slope at middle grey.
    float t=clamp(luma,0.,1.);
    color*=1.+0.60*(t-0.5)*(1.-t);
    color*=mix(vec3(1.),vec3(1.035,0.985,0.92),smoothstep(0.12,0.82,t));
    // Roll off bright channels gradually so skin highlights retain detail.
    vec3 excess=max(color-0.91,vec3(0));
    return min(color,vec3(0.91))+0.09*excess/(0.09+excess);
}
void main(){
    if(!depthPass && arm>=0.5 && all(greaterThanEqual(gl_FragCoord.xy,armOcclusion.xy))
                && all(lessThan(gl_FragCoord.xy,armOcclusion.zw)))discard;
    vec2 uv=uvw.xy/uvw.z;
    if(texels>0.)uv=(floor(uv*texels)+0.5)/texels;
    vec4 c=texture(albedo,uv)*factor*tint;
    if(c.a<cutoff)discard;
    if(depthPass){
        if(c.a<0.35)discard;
        return;
    }
    vec3 illumination=vec3(light);
    if(sceneLightCount>=0){
        illumination=vec3(ambient);
        vec3 n=worldNormal/max(length(worldNormal),1e-6);
        for(int i=0;i<sceneLightCount;i++){
            vec4 source=lightPositions[i];
            vec3 offset=source.xyz-worldPosition;
            float distanceToLight=length(offset);
            vec3 toward=offset/max(distanceToLight,1e-6);
            int row=i*3;
            vec4 rowX=lightConeRows[row];
            float attenuation;
            if(rowX.w>0.){
                vec3 local=-vec3(dot(rowX.xyz,offset),dot(lightConeRows[row+1].xyz,offset),
                    dot(lightConeRows[row+2].xyz,offset));
                float depth=-local.z;
                float alignment=depth/max(length(local),1e-6);
                float edge=smoothstep(rowX.w,mix(rowX.w,1.,0.2),alignment);
                attenuation=edge*(1.-smoothstep(source.w*0.75,source.w,depth));
            }else{
                float falloff=max(1.-distanceToLight/source.w,0.);
                attenuation=falloff*falloff/(1.+distanceToLight*distanceToLight);
            }
            float cosine=max(dot(n,toward),0.);
            if(i==shadowLight && cosine*attenuation>0.){
                attenuation*=visibility(cosine);
                if(materialMode==2)
                    cosine=mix(cosine,smoothstep(0.23,0.40,cosine),0.72);
            }
            illumination+=lightColors[i].rgb*lightColors[i].a*cosine*attenuation;
        }
    }
    vec3 col=c.rgb*mix(vec3(1),vertexColor.rgb,useColor)*illumination;
    if(materialMode==1)col=c.rgb*mix(vec3(1),vertexColor.rgb,useColor);
    if(materialMode==2){
        if(sceneLightCount<0)col=c.rgb*mix(shadeColor,vec3(1),smoothstep(0.65,0.88,light));
        else {
            vec3 direct=max(illumination-vec3(ambient),vec3(0));
            // Keep the fill in shadow and limit the combined key and fill on lit faces.
            vec3 lit=shadeColor*ambient+direct/(1.+0.95*direct);
            col=toonColor(c.rgb*lit);
        }
    }
    if(character && view==0){
        // Lift midtones on humanoids without changing black outlines or clipping white fabric.
        vec3 base=clamp(col,0.,1.);
        vec3 bright=base+0.46*base*(1.-base);
        col=mix(vec3(dot(bright,vec3(.2126,.7152,.0722))),bright,1.10);
    }
    if(view==1)col=c.rgb;
    if(view==2)col=vec3(fract(uv),0);
    if(view==3)col=illumination;
    if(view==4)col=vertexColor.rgb;
    if(view==5)col=vec3(1);
    if(bits>0. && view==0){
        float levels=exp2(bits)-1.;
        ivec2 at=ivec2(gl_FragCoord.xy)%4;
        col=floor(col*levels+0.5+(bayer[at.y*4+at.x]/16.-0.5)*dither)/levels;
    }
    vec4 result=vec4(col,c.a);
    /* EFFECT_CHAIN */
    if(result.a<0.03)discard;
    objectId=pickId;
    pixel=vec4(clamp(result.rgb,0.,1.)*result.a,result.a);
}
