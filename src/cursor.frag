precision highp float;
varying vec2 v_coords;
uniform vec2 size;
void main(){
    vec2 p = v_coords * size;
    float arrow = max(max(1.0-p.x, p.x*0.94-p.y), max(p.y-22.0+p.x*0.72,p.y-16.0));
    float stem = max(abs(p.x-0.44*p.y)-2.4,abs(p.y-19.0)-6.0);
    float d = min(arrow,stem);
    float a = 1.0-smoothstep(0.0,1.0,d);
    gl_FragColor=vec4(vec3(a*(1.0-smoothstep(-2.0,-0.6,d))),a);
}
