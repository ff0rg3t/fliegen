precision highp float;
uniform vec2 size;
uniform float alpha;
varying vec2 v_coords;
void main(){
    vec2 edge=abs(v_coords-0.5)*size-size*0.5+vec2(46.0);
    float d=length(max(edge,0.0))+min(max(edge.x,edge.y),0.0)-16.0;
    float fade=1.0-smoothstep(-12.0,30.0,d);
    gl_FragColor=vec4(0.0,0.0,0.0,alpha*fade*fade);
}
