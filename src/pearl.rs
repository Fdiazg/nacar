// Lo usan main.rs (ícono de la bandeja) y build.rs (ícono del ejecutable) con `include!`,
// así que no puede depender de nada del crate.

/// Una perla: disco con las mismas bandas de color que el nácar, en RGBA de arriba abajo.
pub fn pearl_rgba(side: u32) -> Vec<u8> {
    let r = side as f32 / 2.0;
    let mut px = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
            let (dx, dy) = ((x as f32 + 0.5 - r) / r, (y as f32 + 0.5 - r) / r);
            let d = dx.hypot(dy);
            let alpha = ((0.94 - d) * r).clamp(0.0, 1.0);
            let e = d * 0.7 + dx * 0.35 - dy * 0.3 + 0.1;
            let glow = (1.0 - ((dx + 0.35).hypot(dy + 0.4) * 1.5)).max(0.0).powi(2);
            for (k, phase) in [(1.0, 0.0), (0.93, 0.36), (0.84, 0.58)] {
                let c = 0.62 + 0.34 * (std::f32::consts::TAU * (e * k + phase)).cos() + glow * 0.5;
                px.push((c.clamp(0.0, 1.0) * 255.0) as u8);
            }
            px.push((alpha * 255.0) as u8);
        }
    }
    px
}
