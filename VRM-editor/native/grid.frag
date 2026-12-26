#version 330 core
in vec2 ndc;
layout(location=0) out vec4 pixel;
layout(location=1) out uint objectId;
uniform mat4 inverseProjection;
uniform bool showGrid;
uniform bool studio;
uniform vec3 subject, footL, footR;
float contact(vec2 p, vec3 foot) {
    vec2 d=(p-foot.xy)/(subject.z*vec2(0.058,0.10));
    return foot.z*exp(-dot(d,d)*1.3);
}
float gridLine(vec2 coord) {
    vec2 distanceToLine=abs(fract(coord-0.5)-0.5)/max(fwidth(coord),vec2(0.0001));
    return 1.0-min(min(distanceToLine.x,distanceToLine.y),1.0);
}
void main() {
    vec3 bg=mix(vec3(0.095,0.10,0.105),vec3(0.17,0.175,0.18),smoothstep(-1.0,0.9,ndc.y));
    objectId=0u;
    vec4 nearClip=inverseProjection*vec4(ndc,-1.0,1.0);
    vec4 farClip=inverseProjection*vec4(ndc,1.0,1.0);
    vec3 a=nearClip.xyz/nearClip.w;
    vec3 b=farClip.xyz/farClip.w;
    vec3 direction=normalize(b-a);
    float t=-a.y/(abs(direction.y)>0.0001? direction.y:0.0001);
    vec2 point=(a+t*direction).xz;
    if(studio) {
        // A seamless studio sweep with a soft floor shadow in model space.
        vec3 wall=mix(vec3(0.79,0.82,0.84),vec3(0.59,0.65,0.70),smoothstep(-0.65,1.3,ndc.y));
        vec3 floorColor=vec3(0.76,0.79,0.80);
        bg=mix(wall,floorColor,smoothstep(0.35,1.0,-ndc.y));
        if(t>0.0 && direction.y<0.0) {
            vec2 d=(point-subject.xy)/subject.z;
            float shade=0.17*exp(-dot(d,d)*10.0)+0.23*(contact(point,footL)+contact(point,footR));
            bg*=1.0-shade*smoothstep(0.0,0.08,-direction.y);
        }
        pixel=vec4(bg,1.0);
        return;
    }
    float fine=gridLine(point*4.0);
    float major=gridLine(point);
    float fade=smoothstep(0.0,0.25,abs(direction.y))*(1.0-smoothstep(4.0,19.0,abs(t)));
    if(showGrid && t>0.0) {
        bg=mix(bg,vec3(0.36,0.37,0.38),max(fine*0.16,major*0.52)*fade);
        vec2 axis=1.0-smoothstep(vec2(0.0),max(fwidth(point)*1.5,vec2(0.0001)),abs(point));
        bg=mix(bg,vec3(0.38,0.23,0.30),axis.y*fade*0.78);
        bg=mix(bg,vec3(0.25,0.36,0.54),axis.x*fade*0.78);
    }
    pixel=vec4(bg,1.0);
}

