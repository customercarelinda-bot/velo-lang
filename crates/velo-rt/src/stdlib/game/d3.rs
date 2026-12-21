//! VeloPlay 3D bridge. All indices are checked and scoped to the active window.
use super::*;
use velo_game::{
    canvas::rgba,
    d3::{Camera, Light, Mat4, Quat, Scene, Vec3},
};
fn scene(f: impl FnOnce(&mut Scene) -> Result<i64, String>) -> Result<i64, RtError> {
    session(|s| f(&mut s.graphics.d3).map_err(invalid))
}
fn f(x: i64) -> f32 {
    real(x) as f32
}
fn xyz(x: i64, y: i64, z: i64) -> Vec3 {
    Vec3::new(f(x), f(y), f(z))
}
fn tint(word: i64) -> Vec3 {
    Vec3::from_array(rgba(word as u32, 1.)[..3].try_into().unwrap())
}
fn intensity(c: i64, k: i64) -> Result<Vec3, RtError> {
    let amount = f(k);
    if !amount.is_finite() || amount < 0. {
        return Err(invalid("expected non-negative finite intensity"));
    }
    Ok(tint(c) * amount)
}
fn values(xs: impl IntoIterator<Item = f32>) -> Result<i64, RtError> {
    words(xs.into_iter().map(|x| bits(x as f64)).collect(), false)
}
fn matrix(data: i64) -> Result<Mat4, RtError> {
    let a: [i64; 16] = game_items!(data)
        .try_into()
        .map_err(|_| invalid("Mat4 needs 16 values"))?;
    Ok(Mat4::from_cols_array(&a.map(f)))
}
std_exports! {
    fn velo_game_d3_camera(x,y,z,a,b,c,fov,near,far){
        scene(|s|Ok(s.add_camera(Camera::new(xyz(x,y,z),xyz(a,b,c),f(fov).to_radians(),f(near),f(far))?) as i64))
    }
    fn velo_game_d3_look(id,x,y,z,a,b,c){
        scene(|s|{
            let cam=s.camera_mut(id as usize)?;
            *cam=Camera::new(xyz(x,y,z),xyz(a,b,c),cam.fov,cam.near,cam.far)?;
            Ok(0)
        })
    }
    fn velo_game_d3_control(id,orbit,speed,sensitivity){
        session(|s|{
            s.graphics.d3.camera_mut(id as usize).map_err(invalid)?
                .control(&s.input,s.clock.dt() as f32,f(speed),f(sensitivity),orbit!=0).map_err(invalid)?;
            Ok(0)
        })
    }
    fn velo_game_d3_view(id,aspect){
        if f(aspect)<=0.||!f(aspect).is_finite(){return Err(invalid("invalid aspect ratio"))}
        session(|s|{
            let cam=s.graphics.d3.camera_mut(id as usize).map_err(invalid)?;
            values(cam.view_projection(f(aspect)).to_cols_array())
        })
    }
    fn velo_game_d3_position(id){
        session(|s|values(s.graphics.d3.camera_mut(id as usize).map_err(invalid)?.eye.to_array()))
    }
    fn velo_game_d3_begin(id){scene(|s|{s.begin(id as usize)?;Ok(0)})}
    fn velo_game_d3_primitive(kind){scene(|s|Ok(s.primitive(kind)? as i64))}
    fn velo_game_d3_load(path){
        let file=game_str!(path);
        scene(|s|Ok(s.load(file)? as i64))
    }
    fn velo_game_d3_texture(id,path){
        let file=game_str!(path);
        scene(|s|Ok(s.textured(id as usize,file)? as i64))
    }
    fn velo_game_d3_draw(id,x,y,z,qx,qy,qz,qw,sx,sy,sz,color,grid){
        scene(|s|{
            s.draw(id as usize,xyz(x,y,z),Quat::from_xyzw(f(qx),f(qy),f(qz),f(qw)),xyz(sx,sy,sz),(rgba(color as u32,1.),f(grid)))?;
            Ok(0)
        })
    }
    fn velo_game_d3_instances(){scene(|s|Ok(s.draws.len() as i64))}
    fn velo_game_d3_sun(x,y,z,color,power,shadows){
        let light=intensity(color,power)?;
        scene(|s|{
            s.sun=xyz(x,y,z).try_normalize().ok_or("zero or invalid light direction")?;
            s.sun_color=light;s.shadows=shadows!=0;Ok(0)
        })
    }
    fn velo_game_d3_point(x,y,z,color,power,range){
        let light=Light{position:xyz(x,y,z),color:intensity(color,power)?,range:f(range)};
        scene(|s|{s.point(light)?;Ok(0)})
    }
    fn velo_game_d3_ambient(color,power){
        let light=intensity(color,power)?;
        scene(|s|{s.ambient=light;Ok(0)})
    }
    fn velo_game_d3_sky(top,bottom){
        scene(|s|{s.skybox("")?;s.sky_top=tint(top);s.sky_bottom=tint(bottom);Ok(0)})
    }
    fn velo_game_d3_skybox(path){
        let path=game_str!(path);
        scene(|s|{s.skybox(path)?;Ok(0)})
    }
    fn velo_game_d3_fog(color,density){
        if !f(density).is_finite()||f(density)<0.{return Err(invalid("invalid fog density"))}
        scene(|s|{s.fog=tint(color);s.density=f(density);Ok(0)})
    }
    fn velo_game_d3_matrix(x,y,z,qx,qy,qz,qw,sx,sy,sz){
        let q=Quat::from_xyzw(f(qx),f(qy),f(qz),f(qw));
        if !q.length_squared().is_finite()||q.length_squared()<1e-12{return Err(invalid("invalid quaternion"))}
        values(Mat4::from_scale_rotation_translation(xyz(sx,sy,sz),q.normalize(),xyz(x,y,z)).to_cols_array())
    }
    fn velo_game_d3_mul(a,b){values((matrix(a)?*matrix(b)?).to_cols_array())}
    fn velo_game_d3_project(data,x,y,z){
        let p=matrix(data)?*xyz(x,y,z).extend(1.);
        if p.w.abs()<1e-9{return Err(invalid("point lies on projection plane"))}
        values((p.truncate()/p.w).to_array())
    }
}
