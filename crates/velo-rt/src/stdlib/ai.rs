//! Shared mutable agent state is locked per handle. Noise tables are immutable.
use super::*;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use velo_ext::ai::{Fsm, PerlinNoise, QLearningAgent, SeededRng, SimplexNoise, WfcGenerator};

fn lock<'a, T>(id: i64) -> Result<MutexGuard<'a, T>, RtError> {
    get::<Mutex<T>>(id)?
        .lock()
        .map_err(|_| invalid("AI lock poisoned"))
}

fn index(n: i64) -> Result<usize, RtError> {
    usize::try_from(n).map_err(|_| invalid("invalid AI index or size"))
}

fn real(x: i64) -> f64 {
    f64::from_bits(x as u64)
}

fn coord(x: i64) -> Result<f64, RtError> {
    let x = real(x);
    if x.abs() <= 1.0e12 {
        Ok(x)
    } else {
        Err(invalid("noise coordinate exceeds the supported range"))
    }
}

std_exports! {
    fn velo_std_ai_fsm_new(initial) {
        owned(Mutex::new(Fsm::new(text(initial)?)))
    }
    fn velo_std_ai_fsm_on(id,source,event,target) {
        lock::<Fsm>(id)?.on(text(source)?, text(event)?, text(target)?);
        Ok(retain(id))
    }
    fn velo_std_ai_fsm_state(id) {
        Ok(crate::collections::intern::lookup(lock::<Fsm>(id)?.state().as_bytes())? as i64)
    }
    fn velo_std_ai_fsm_send(id,event) {
        Ok(crate::collections::intern::lookup(lock::<Fsm>(id)?.send(text(event)?).as_bytes())? as i64)
    }
    fn velo_std_ai_q_new(states,actions,alpha,gamma,epsilon,seed) {
        let agent = QLearningAgent::new(index(states)?, index(actions)?, real(alpha),
            real(gamma), real(epsilon), seed as u64).map_err(invalid)?;
        owned(Mutex::new(agent))
    }
    fn velo_std_ai_q_value(id,state,action) {
        let q = lock::<QLearningAgent>(id)?.q_value(index(state)?, index(action)?).map_err(invalid)?;
        Ok(q.to_bits() as i64)
    }
    fn velo_std_ai_q_best(id,state) {
        Ok(lock::<QLearningAgent>(id)?.best_action(index(state)?).map_err(invalid)? as i64)
    }
    fn velo_std_ai_q_choose(id,state) {
        Ok(lock::<QLearningAgent>(id)?.choose_action(index(state)?).map_err(invalid)? as i64)
    }
    fn velo_std_ai_q_train(id,state,action,reward,next,terminal) {
        let next = if terminal != 0 { None } else { Some(index(next)?) };
        let q = lock::<QLearningAgent>(id)?.train(index(state)?, index(action)?, real(reward), next).map_err(invalid)?;
        Ok(q.to_bits() as i64)
    }
    fn velo_std_ai_q_save(id,path) {
        io::unit(lock::<QLearningAgent>(id)?.save(Path::new(text(path)?)))
    }
    fn velo_std_ai_q_load(path) {
        io::fallible(QLearningAgent::load(Path::new(text(path)?)), true, |q| owned(Mutex::new(q)))
    }
    fn velo_std_ai_rng_new(seed) {
        owned(Mutex::new(SeededRng::new(seed as u64)))
    }
    fn velo_std_ai_rng_next(id) {
        Ok(lock::<SeededRng>(id)?.next_u64() as i64)
    }
    fn velo_std_ai_rng_random(id) {
        Ok(lock::<SeededRng>(id)?.random().to_bits() as i64)
    }
    fn velo_std_ai_rng_range(id,low,high) {
        lock::<SeededRng>(id)?.range(low, high).map_err(invalid)
    }
    fn velo_std_ai_perlin_new(seed) {
        owned(PerlinNoise::new(seed as u64))
    }
    fn velo_std_ai_perlin_2d(id,x,y) {
        Ok(get::<PerlinNoise>(id)?.sample2d(coord(x)?, coord(y)?).to_bits() as i64)
    }
    fn velo_std_ai_perlin_3d(id,x,y,z) {
        Ok(get::<PerlinNoise>(id)?.sample3d(coord(x)?, coord(y)?, coord(z)?).to_bits() as i64)
    }
    fn velo_std_ai_simplex_new(seed) {
        owned(SimplexNoise::new(seed as u64))
    }
    fn velo_std_ai_simplex_2d(id,x,y) {
        Ok(get::<SimplexNoise>(id)?.sample2d(coord(x)?, coord(y)?).to_bits() as i64)
    }
    fn velo_std_ai_simplex_3d(id,x,y,z) {
        Ok(get::<SimplexNoise>(id)?.sample3d(coord(x)?, coord(y)?, coord(z)?).to_bits() as i64)
    }
    fn velo_std_ai_wfc_new(width,height,tiles) {
        let wfc = WfcGenerator::new(index(width)?,index(height)?,index(tiles)?).map_err(invalid)?;
        owned(Mutex::new(wfc))
    }
    fn velo_std_ai_wfc_forbid(id,a,b) {
        lock::<WfcGenerator>(id)?.forbid(index(a)?,index(b)?).map_err(invalid)?;
        Ok(retain(id))
    }
    fn velo_std_ai_wfc_pin(id,x,y,tile) {
        lock::<WfcGenerator>(id)?.pin(index(x)?,index(y)?,index(tile)?).map_err(invalid)?;
        Ok(retain(id))
    }
    fn velo_std_ai_wfc_generate(id,seed) {
        io::fallible(lock::<WfcGenerator>(id)?.generate(seed as u64), true, |v| words(v, false))
    }
}
