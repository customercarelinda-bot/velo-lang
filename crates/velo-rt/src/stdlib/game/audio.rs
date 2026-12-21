//! Handles are local to the game thread. Decoders and the output callback
//! never retain a Velo pointer. Opening a window alone does not open audio.
use super::super::math::Xoshiro;
use super::*;
use std::{collections::HashMap, path::PathBuf, sync::Arc};
use velo_game::audio::{
    Audio, Bus, Listener, Play,
    decode::{self, Clip, Music},
    synth::{Recipe, Synth},
};

struct Track {
    music: Music,
    points: (f64, f64),
    voice: Option<u64>,
    playback: Option<(bool, f32)>,
}
#[derive(Default)]
struct Bank {
    engine: Option<Audio>,
    suspended: bool,
    sounds: Vec<Arc<Clip>>,
    paths: HashMap<PathBuf, usize>,
    music: Vec<Track>,
}
impl Bank {
    fn engine(&mut self) -> &mut Audio {
        self.engine.get_or_insert_with(|| {
            let audio = Audio::open();
            audio.set_focused(!self.suspended);
            audio
        })
    }
    fn track(&mut self, id: i64) -> Result<&mut Track, String> {
        self.music
            .get_mut(id as usize)
            .ok_or_else(|| "invalid Music handle".into())
    }
    fn play_music(
        &mut self,
        id: i64,
        repeat: bool,
        fade: f32,
        volume: f32,
        previous: Option<u64>,
    ) -> Result<i64, String> {
        let track = self.track(id)?;
        let points = repeat.then_some(track.points);
        let music = track.music.clone();
        let old = track.voice;
        let next = self.engine().music(
            &music,
            points,
            Play {
                fade,
                volume,
                ..Play::default()
            },
            previous.or(old),
        )?;
        if let Some(active) = old.filter(|_| previous.is_some() && previous != old) {
            self.engine().stop(active, 0.)?
        }
        let track = self.track(id)?;
        track.voice = Some(next);
        track.playback = Some((repeat, volume));
        Ok(next as i64)
    }

    fn reload(&mut self, path: &std::path::Path) -> Result<bool, String> {
        let mut changed = false;
        let name = path.to_str().ok_or("expected UTF-8 audio path")?;
        if let Some(&id) = self.paths.get(path) {
            // Active one-shots hold an Arc to the old PCM until they finish.
            self.sounds[id] = Arc::new(decode::load(name)?);
            changed = true;
        }
        for i in 0..self.music.len() {
            if self.music[i].music.path() != path {
                continue;
            }
            let music = Music::open(name)?;
            let previous = std::mem::replace(&mut self.music[i].music, music);
            if let Some(voice) = self.music[i].voice
                && let Some((repeat, volume)) = self.music[i].playback
                && self.engine().playing(voice)
                && let Err(e) = self.play_music(i as i64, repeat, 0.05, volume, None)
            {
                self.music[i].music = previous;
                return Err(e);
            }
            changed = true;
        }
        Ok(changed)
    }
}

pub(super) fn reload(path: &std::path::Path) -> Result<bool, String> {
    BANK.with(|b| b.borrow_mut().reload(path))
}
thread_local! {
    static BANK: RefCell<Bank> = RefCell::new(Bank::default());
    static RNG:RefCell<Xoshiro>=RefCell::new(Xoshiro::seed(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos() as u64));
}
pub(super) fn shutdown() {
    BANK.with(|b| *b.borrow_mut() = Bank::default());
}
pub(super) fn set_focused(focused: bool) {
    BANK.with_borrow_mut(|bank| {
        if bank.suspended == focused {
            bank.suspended = !focused;
            if let Some(engine) = &bank.engine {
                engine.set_focused(focused);
            }
        }
    });
}
pub(super) fn reap() {
    BANK.with(|b| {
        if let Some(a) = &mut b.borrow_mut().engine {
            a.reap()
        }
    });
}
fn bank(f: impl FnOnce(&mut Bank) -> Result<i64, String>) -> Result<i64, RtError> {
    BANK.with(|b| f(&mut b.borrow_mut())).map_err(invalid)
}
fn control(f: impl FnOnce(&mut Audio) -> Result<(), String>) -> Result<i64, RtError> {
    bank(|b| {
        f(b.engine())?;
        Ok(0)
    })
}
fn float(v: i64) -> f32 {
    real(v) as f32
}
fn bus(id: i64) -> Result<Bus, RtError> {
    match id {
        0 => Ok(Bus::Master),
        1 => Ok(Bus::Music),
        2 => Ok(Bus::Sfx),
        _ => Err(invalid("unknown audio bus")),
    }
}
fn settings(volume: i64, pan: i64, spatial: i64, xyz: [i64; 3]) -> Play {
    Play {
        volume: float(volume),
        pan: float(pan),
        position: (spatial != 0).then(|| xyz.map(float)),
        ..Play::default()
    }
}

std_exports! {
    fn velo_game_audio_rand(low,high){
        let (lo,hi)=(real(low),real(high));
        if !(lo.is_finite()&&hi.is_finite()&&lo<=hi){return Err(invalid("invalid random pitch range"))}
        let x=RNG.with(|r|(r.borrow_mut().next()>>11) as f64/(1u64<<53) as f64);
        Ok(bits(lo*(1.-x)+hi*x))
    }
    fn velo_game_audio_available(){bank(|b|Ok(b.engine().available() as i64))}
    fn velo_game_audio_error(){BANK.with(|b|string(b.borrow_mut().engine().error().unwrap_or("")))}
    fn velo_game_audio_rate(){bank(|b|Ok(b.engine().rate() as i64))}
    fn velo_game_audio_peak(){bank(|b|Ok(bits(b.engine().peak() as f64)))}
    fn velo_game_audio_volume(index){
        let channel=bus(index)?;
        bank(|b|Ok(bits(b.engine().volume(channel) as f64)))
    }
    fn velo_game_audio_set_volume(index,level){
        let channel=bus(index)?;
        control(|a|a.set_volume(channel,float(level)))
    }
    fn velo_game_audio_mute(muted){control(|a|a.mute(muted!=0))}
    fn velo_game_audio_listener(x,y,z,range,rx,ry,rz){
        control(|a|a.listen(Listener{position:[x,y,z].map(float),range:float(range),right:[rx,ry,rz].map(float)}))
    }
    fn velo_game_audio_stop_all(fade){control(|a|a.stop(0,float(fade)))}
    fn velo_game_audio_close(){shutdown();Ok(0)}
    fn velo_game_voice_stop(id,fade){
        if id<=0{return Err(invalid("invalid voice"))}
        control(|a|a.stop(id as u64,float(fade)))
    }
    fn velo_game_voice_pause(id,paused){control(|a|a.pause(id as u64,paused!=0))}
    fn velo_game_voice_position(id,x,y,z){control(|a|a.place(id as u64,[x,y,z].map(float)))}
    fn velo_game_voice_playing(id){bank(|b|Ok(b.engine().playing(id as u64) as i64))}
    fn velo_game_sound_load(path){
        let name=text(path)?;
        bank(|b|{
            let file=velo_game::vpak::canonicalize(name).map_err(|e|format!("Sound.load({name}): {e}"))?;
            if let Some(&id)=b.paths.get(&file){return Ok(id as i64)}
            let clip=decode::load(name)?;
            let id=b.sounds.len();
            b.sounds.push(Arc::new(clip));
            b.paths.insert(file,id);
            Ok(id as i64)
        })
    }
    fn velo_game_sound_play(id,volume,pitch,pan,repeat,spatial,x,y,z){
        bank(|b|{
            let clip=b.sounds.get(id as usize).ok_or("invalid Sound handle")?.clone();
            let p=settings(volume,pan,spatial,[x,y,z]);
            Ok(b.engine().sound(clip,float(pitch),repeat!=0,p)? as i64)
        })
    }
    fn velo_game_music_open(path){
        let name=text(path)?;
        bank(|b|{
            let music=Music::open(name)?;
            let id=b.music.len();
            b.music.push(Track{music,points:(0.,0.),voice:None,playback:None});
            Ok(id as i64)
        })
    }
    fn velo_game_music_points(id,start,end){
        bank(|b|{
            let (a,z)=(real(start),real(end));
            if !a.is_finite()||!z.is_finite()||a<0.||a>=z{return Err("loop_points expects start < end in seconds".into())}
            b.track(id)?.points=(a,z);
            Ok(0)
        })
    }
    fn velo_game_music_play(id,repeat,fade,volume){
        bank(|b|b.play_music(id,repeat!=0,float(fade),float(volume),None))
    }
    fn velo_game_music_crossfade(id,other,fade,volume){
        bank(|b|{
            let old=b.track(id)?.voice;
            b.play_music(other,true,float(fade),float(volume),old)
        })
    }
    fn velo_game_music_stop(id,fade){
        bank(|b|{
            if let Some(v)=b.track(id)?.voice{b.engine().stop(v,float(fade))?}
            Ok(0)
        })
    }
    fn velo_game_synth(wave,freq,to,dur,attack,decay,sustain,release,cutoff,volume,pan,spatial,x,y,z){
        let recipe=Recipe{wave:nonnegative(wave)?,start:float(freq),end:if real(to)==0.{float(freq)}else{float(to)},dur:float(dur),attack:float(attack),decay:float(decay),sustain:float(sustain),release:float(release),cutoff:float(cutoff)};
        bank(|b|{
            let a=b.engine();
            let s=Synth::new(recipe,a.rate())?;
            Ok(a.synth(s,settings(volume,pan,spatial,[x,y,z]),None)? as i64)
        })
    }
    fn velo_game_preset(id,volume,pan){
        let id=nonnegative(id)?;
        bank(|b|{
            let a=b.engine();
            let s=Synth::preset(id,a.rate())?;
            Ok(a.synth(s,Play{volume:float(volume),pan:float(pan),..Default::default()},None)? as i64)
        })
    }
    fn velo_game_melody(notes,bpm,wave,repeat,volume,fade,previous){
        let score=text(notes)?;
        let wave=nonnegative(wave)?;
        bank(|b|{
            let a=b.engine();
            let s=Synth::melody(score,bpm as f32,wave,repeat!=0,a.rate())?;
            Ok(a.synth(s,Play{bus:Bus::Music,volume:float(volume),fade:float(fade),..Default::default()},(previous>0).then_some(previous as u64))? as i64)
        })
    }
}
