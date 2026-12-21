//! HUD calls borrow the current session for drawing only. Sound playback
//! happens in the Velo wrapper after releasing the graphics borrow.
use super::*;
use velo_game::{
    canvas::Graphics,
    ui::{Area, Ui, panel},
};

fn widget(f: impl FnOnce(&mut Ui, &mut Graphics) -> Result<i64, String>) -> Result<i64, RtError> {
    session(|s| s.graphics.hud(|g| f(&mut s.ui, g)).map_err(invalid))
}
fn px(word: i64) -> f32 {
    real(word) as f32
}
fn area(x: i64, y: i64, w: i64, h: i64) -> Area {
    Area::new(px(x), px(y), px(w), px(h))
}
std_exports! {
    fn velo_game_ui_button(title,x,y,w,h,color,id){
        let title=game_str!(title);
        widget(|ui,g|Ok(ui.button(g,area(x,y,w,h),title,color as u32,id)? as i64))
    }
    fn velo_game_ui_health_bar(x,y,w,h,current,max,color,id){
        widget(|ui,g|{
            ui.health_bar(g,area(x,y,w,h),px(current),px(max),color as u32,id)?;
            Ok(0)
        })
    }
    fn velo_game_ui_panel(x,y,w,h,color){
        widget(|_,g|{panel(g,area(x,y,w,h),color as u32)?;Ok(0)})
    }
    fn velo_game_ui_slider(title,x,y,w,value,min,max,id){
        let title=game_str!(title);
        widget(|ui,g|{
            let a=Area::new(px(x),px(y),px(w),46.);
            Ok(bits(ui.slider(g,title,a,px(value),px(min)..=px(max),id)? as f64))
        })
    }
    fn velo_game_ui_checkbox(title,x,y,checked,id){
        let title=game_str!(title);
        widget(|ui,g|Ok(ui.checkbox(g,title,Vec2::new(px(x),px(y)),checked!=0,id)? as i64))
    }
    fn velo_game_ui_dialog_box(value,x,y,w,h,cps,id){
        let line=game_str!(value);
        widget(|ui,g|Ok(ui.dialog_box(g,line,area(x,y,w,h),px(cps),id)? as i64))
    }
    fn velo_game_ui_joystick(x,y,radius,deadzone,id){
        widget(|ui,g|Ok(bits(ui.joystick(g,Vec2::new(px(x),px(y)),px(radius),px(deadzone),id)?.x as f64)))
    }
    fn velo_game_ui_stick_y(){
        session(|s|axis_value(s.ui.stick,1))
    }
}
