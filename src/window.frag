#version 100
//_DEFINES_
#ifdef EXTERNAL
#extension GL_OES_EGL_image_external : require
#endif
precision highp float;
#ifdef EXTERNAL
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif
uniform float alpha;
uniform vec2 extent;
uniform vec2 effect;
varying vec2 v_coords;
void main(){
    vec4 c=texture2D(tex,v_coords);
    if(effect.y>0.0){
        vec2 d=effect.y/extent;
        vec2 e=vec2(d.x,-d.y);
        c=0.25*c+0.1875*(texture2D(tex,v_coords+d)+texture2D(tex,v_coords-d)
            +texture2D(tex,v_coords+e)+texture2D(tex,v_coords-e));
    }
#ifdef NO_ALPHA
    c.a=1.0;
#endif
    float r=min(effect.x,min(extent.x,extent.y)*0.5);
    vec2 gap=abs(v_coords-0.5)*extent-extent*0.5+r;
    float dist=length(max(gap,0.0))+min(max(gap.x,gap.y),0.0)-r;
    gl_FragColor=c*alpha*(1.0-smoothstep(-1.0,0.0,dist));
}
