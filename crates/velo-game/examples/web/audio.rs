//! Decode and synthesize PCM in Rust. Route it through browser Web Audio
//! after the user's play gesture. Repeated loads share a single AudioBuffer.
use super::*;
use std::cell::RefCell;
use std::collections::BTreeMap;
use velo_game::audio::{
    decode,
    synth::{Recipe, Synth},
};

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(catch, js_namespace=VeloHost)]
    fn buffer(data: &[f32], rate: u32, channels: u32, cache: bool) -> Result<i64, JsValue>;
    #[wasm_bindgen(catch, js_namespace=VeloHost)]
    fn play(
        id: i64,
        volume: f64,
        pitch: f64,
        pan: f64,
        repeat: bool,
        music: bool,
        fade: f64,
    ) -> Result<i64, JsValue>;
    #[wasm_bindgen(catch, js_namespace=VeloHost)]
    fn control(op: &str, id: i64, a: f64, b: f64) -> Result<f64, JsValue>;
    #[wasm_bindgen(catch, js_namespace=VeloHost)]
    fn spatialize(id: i64, coords: &[f64]) -> Result<(), JsValue>;
}
thread_local! {
    static SOUNDS:RefCell<BTreeMap<String,i64>>=RefCell::default();
}
fn bits(n: f64) -> i64 {
    n.to_bits() as i64
}
fn real(n: i64) -> f64 {
    f64::from_bits(n as u64)
}
fn f(v: i64) -> f32 {
    real(v) as f32
}
const RATE: u32 = 44100;
pub fn shutdown() {
    SOUNDS.with_borrow_mut(|s| s.clear());
    let _ = control("clear", 0, 0., 0.);
}
fn clip(path: i64) -> Result<i64, String> {
    let path = text(path)?;
    SOUNDS.with_borrow_mut(|sounds| {
        if let Some(&id) = sounds.get(&path) {
            return Ok(id);
        }
        let pcm = decode::load(&path)?;
        let id = buffer(bytemuck::cast_slice(&pcm.frames), pcm.rate, 2, true).map_err(error)?;
        sounds.insert(path, id);
        Ok(id)
    })
}
fn synth(
    mut s: Synth,
    volume: i64,
    pan: i64,
    music: bool,
    repeat: bool,
    fade: f64,
) -> Result<i64, String> {
    let data: Vec<_> = std::iter::from_fn(|| s.next_sample())
        .take(RATE as usize * 120 + 1)
        .collect();
    if data.len() > RATE as usize * 120 {
        return Err("Web Audio synth limit is 120 seconds".into());
    }
    let id = buffer(&data, RATE, 1, false).map_err(error)?;
    play(id, real(volume), 1., real(pan), repeat, music, fade).map_err(error)
}
fn ctl(op: &str, id: i64, a: i64, b: i64) -> Result<i64, String> {
    control(op, id, real(a), real(b))
        .map(|x| x as i64)
        .map_err(error)
}
std_exports! {
    fn velo_game_audio_listener(x,y,z,range,rx,ry,rz){
        spatialize(0,&[x,y,z,range,rx,ry,rz].map(real)).map_err(error)?;
        Ok(0)
    }
    fn velo_game_audio_peak(){control("peak",0,0.,0.).map(bits).map_err(error)}
    fn velo_game_audio_available(){Ok(1)}
    fn velo_game_audio_error(){string("")}
    fn velo_game_audio_rate(){ctl("rate",0,0,0)}
    fn velo_game_audio_volume(index){control("get",index,0.,0.).map(bits).map_err(error)}
    fn velo_game_audio_set_volume(index,level){ctl("set",index,level,0)}
    fn velo_game_audio_mute(muted){ctl("mute",muted,0,0)}
    fn velo_game_audio_stop_all(fade){ctl("stop",0,fade,0)}
    fn velo_game_audio_close(){shutdown();Ok(0)}
    fn velo_game_audio_rand(low,high){Ok(bits(real(low)+js_sys::Math::random()*(real(high)-real(low))))}
    fn velo_game_sound_load(path){clip(path)}
    fn velo_game_sound_play(id,volume,pitch,pan,repeat,spatial,x,y,z){
        let voice=play(id,real(volume),real(pitch),real(pan),repeat!=0,false,0.).map_err(error)?;
        if spatial!=0{spatialize(voice,&[x,y,z].map(real)).map_err(error)?}
        Ok(voice)
    }
    fn velo_game_music_open(path){clip(path)}
    fn velo_game_music_points(id,start,end){ctl("loop",id,start,end)}
    fn velo_game_music_play(id,repeat,fade,volume){play(id,real(volume),1.,0.,repeat!=0,true,real(fade)).map_err(error)}
    fn velo_game_music_stop(id,fade){ctl("musicStop",id,fade,0)}
    fn velo_game_music_crossfade(id,other,fade,volume){
        ctl("musicStop",id,fade,0)?;
        play(other,real(volume),1.,0.,true,true,real(fade)).map_err(error)
    }
    fn velo_game_voice_stop(id,fade){ctl("stop",id,fade,0)}
    fn velo_game_voice_pause(id,paused){ctl("pause",id,bits(paused as f64),0)}
    fn velo_game_voice_position(id,x,y,z){
        spatialize(id,&[x,y,z].map(real)).map_err(error)?;
        Ok(0)
    }
    fn velo_game_voice_playing(id){ctl("playing",id,0,0)}
    fn velo_game_synth(wave,freq,to,dur,attack,decay,sustain,release,cutoff,volume,pan,spatial,x,y,z){
        let recipe=Recipe{wave:wave as u32,start:f(freq),end:if to==0{f(freq)}else{f(to)},dur:f(dur),attack:f(attack),decay:f(decay),sustain:f(sustain),release:f(release),cutoff:f(cutoff)};
        let voice=synth(Synth::new(recipe,RATE)?,volume,pan,false,false,0.)?;
        if spatial!=0{spatialize(voice,&[x,y,z].map(real)).map_err(error)?}
        Ok(voice)
    }
    fn velo_game_preset(id,volume,pan){
        synth(Synth::preset(id as u32,RATE)?,volume,pan,false,false,0.)
    }
    fn velo_game_melody(notes,bpm,wave,repeat,volume,fade,previous){
        let s=Synth::melody(&text(notes)?,bpm as f32,wave as u32,false,RATE)?;
        if previous>0{ctl("stop",previous,fade,0)?;}
        synth(s,volume,0,true,repeat!=0,real(fade))
    }
}
