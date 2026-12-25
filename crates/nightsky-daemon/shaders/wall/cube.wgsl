// Cube: every screen together is one face of a cube that turns along the
// axis to show the new picture on the next face.
fn transition(uv: vec2<f32>) -> Mix {
    let p = progress();
    let c = canvas_at(uv);
    let w = canvas_ratio();
    let x = c.x / w;
    // The fold between the faces moves from the right edge to the left.
    let fold = 1.0 - p;
    let depth = 0.22 * bell(p);
    var r: Mix;
    r.deco = vec4<f32>(0.0);
    var col: vec4<f32>;
    var m = 0.0;
    var shadeby = 1.0;
    if (x < fold) {
        // The old face, squeezed towards the fold and shrinking away.
        let fx = x / max(fold, 1e-4);
        let scale = 1.0 - depth * fx;
        let fy = (c.y - 0.5) / scale + 0.5;
        r.from_c = from_at(uv_of(vec2<f32>(fx * w, fy)));
        r.to_c = r.from_c;
        shadeby = 1.0 - 0.5 * p * fx;
        if (fy < 0.0 || fy > 1.0) {
            r.from_c = solid(vec3<f32>(0.0));
            r.to_c = r.from_c;
        }
    } else {
        let fx = (x - fold) / max(1.0 - fold, 1e-4);
        let scale = 1.0 - depth * (1.0 - fx);
        let fy = (c.y - 0.5) / scale + 0.5;
        r.to_c = to_at(uv_of(vec2<f32>(fx * w, fy)));
        r.from_c = r.to_c;
        m = 1.0;
        shadeby = 1.0 - 0.5 * (1.0 - p) * (1.0 - fx);
        if (fy < 0.0 || fy > 1.0) {
            r.to_c = solid(vec3<f32>(0.0));
            r.from_c = r.to_c;
        }
    }
    r.from_c = shade(r.from_c, shadeby);
    r.to_c = shade(r.to_c, shadeby);
    r.m = m;
    r.deco = light(u.edge, exp(-pow((x - fold) * 300.0, 2.0)) * 0.4 * bell(p));
    return r;
}
