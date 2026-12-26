#version 330 core
in vec2 ndc;
out vec4 pixel;
uniform sampler2D sceneColor;
uniform usampler2D objectIds;
uniform uint selected;
uniform int radius;
uniform vec4 tape; // strength, chroma spread, noise, tracking
uniform vec2 clockTint;

float hash(vec2 p){
    vec3 h=fract(p.xyx*vec3(.1031,.1030,.0973));
    h+=dot(h,h.yzx+33.33);
    return fract((h.x+h.y)*h.z);
}

// Interpolate horizontally even when the PS1 target uses nearest filtering.
vec4 sampleLine(ivec2 p,float dx,int width){
    int x=p.x+int(floor(dx));
    vec4 a=texelFetch(sceneColor,ivec2(clamp(x,0,width-1),p.y),0);
    vec4 b=texelFetch(sceneColor,ivec2(clamp(x+1,0,width-1),p.y),0);
    return mix(a,b,fract(dx));
}

vec4 playback(ivec2 p,ivec2 size,vec2 uv,vec4 original){
    float t=clockTint.x, field=floor(t*59.94);
    float line=floor(uv.y*min(480.,float(size.y)));
    float unit=max(.6,float(size.y)/480.);
    float jitter=hash(vec2(line,field))-.5;
    float band=1.-smoothstep(.002,.036,abs(uv.y-(fract(t*.147)*1.2-.1)));
    band*=smoothstep(.15,.95,sin(t*3.1));
    float head=1.-smoothstep(.008,.035,uv.y+.003*sin(t*19.));
    float slip=tape.w*(band+head);
    float dx=unit*tape.w*(.52*sin(line*.043+t*4.)+.7*jitter+.65*sin(t*2.7))
             +unit*slip*(7.+jitter*13.);
    vec4 base=sampleLine(p,dx,size.x);
    if(base.a<.001) return mix(original,vec4(0.),tape.x);

    // Luma retains detail while the delayed chroma signal has a wider footprint.
    vec3 rgb=base.rgb/base.a;
    vec4 nearPair=sampleLine(p,dx-unit,size.x)+sampleLine(p,dx+unit,size.x);
    vec4 wide=nearPair+sampleLine(p,dx-3.*unit,size.x)
             +sampleLine(p,dx-5.*unit,size.x)+sampleLine(p,dx+2.*unit,size.x);
    const vec3 weights=vec3(.299,.587,.114);
    float y=dot(rgb,weights);
    float soft=dot((nearPair.rgb+base.rgb)/(nearPair.a+base.a),weights);
    vec3 color=mix(rgb,(wide.rgb+base.rgb)/(wide.a+base.a),tape.y);
    vec3 chroma=color-dot(color,weights);
    vec4 echo=sampleLine(p,dx-7.*unit,size.x);
    y=mix(y,soft,.38);
    y+=.09*tape.y*(dot(echo.rgb,weights)-echo.a*y);
    float grain=hash(vec2(floor(uv.x*720.),line)+vec2(field,field*.13))-.5;
    float dropout=step(.992,hash(vec2(line,field*.5)))*
        (1.-smoothstep(.0,.13,abs(uv.x-hash(vec2(field,line)))));
    y+=(grain*.145+jitter*.039+dropout*.56)*tape.z+slip*grain*.36;
    y*=.982+.018*cos(3.141593*line)+.008*sin(t*11.);
    vec3 signal=vec3(y)+chroma*(.94-.32*slip);
    signal+=clockTint.y*(vec3(.014,.038,.079)-y*vec3(.082,.039,.028));
    return mix(original,vec4(clamp(signal,0.,1.)*base.a,base.a),tape.x);
}

void main(){
    vec2 uv=ndc*0.5+0.5;
    ivec2 size=textureSize(objectIds,0);
    ivec2 p=clamp(ivec2(uv*vec2(size)),ivec2(0),size-1);
    vec4 background=texelFetch(sceneColor,p,0);
    if(tape.x>0.) background=playback(p,size,uv,background);
    if(selected==0u){ pixel=background; return; }
    bool center=texelFetch(objectIds,p,0).r==selected;
    float edge=0.;
    const ivec2 ring[8]=ivec2[](ivec2(-1,0),ivec2(1,0),ivec2(0,-1),ivec2(0,1),
        ivec2(-1,-1),ivec2(1,-1),ivec2(-1,1),ivec2(1,1));
    for(int i=0;i<8;i++){
        bool neighbor=texelFetch(objectIds,clamp(p+ring[i]*radius,ivec2(0),size-1),0).r==selected;
        if(!center&&neighbor)edge=1.;
    }
    pixel=vec4(mix(background.rgb,vec3(1.,0.64,0.22),edge*0.96),1.);
}


