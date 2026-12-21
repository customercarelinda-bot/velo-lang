//! Each Velo handle owns a lock. Clones share pixels until the next write.
//! Acquire one lock at a time, even for self-paste and duplicate atlas frames.
use super::*;
use std::sync::{Mutex, MutexGuard};
use velo_ext::img::Image;

type Word = Result<i64, RtError>;

fn number<T: TryFrom<i64>>(n: i64) -> Result<T, RtError> {
    T::try_from(n).map_err(|_| invalid(format!("invalid image argument {n}")))
}

fn float(n: i64) -> f32 {
    f64::from_bits(n as u64) as f32
}

fn handle(img: Image) -> Word {
    owned(Mutex::new(img))
}

fn lock<'a>(id: i64) -> Result<MutexGuard<'a, Image>, RtError> {
    get::<Mutex<Image>>(id)?
        .lock()
        .map_err(|_| invalid("image lock poisoned"))
}

fn split(images: Vec<Image>) -> Word {
    let mut out = Words {
        data: VeloVec::with_capacity(images.len()).into(),
        refs: true,
    };
    for image in images {
        let id = handle(image)?;
        if let Err(error) = out.data.try_push(id) {
            release(id);
            return Err(error);
        }
    }
    owned(out)
}

std_exports! {
    fn velo_std_img_hex(value) {
        Ok(velo_ext::img::hex(text(value)?).map_err(invalid)? as i64)
    }
    fn velo_std_img_new(w,h,color) {
        handle(Image::new(number(w)?,number(h)?,number(color)?).map_err(invalid)?)
    }
    fn velo_std_img_open(path) {
        handle(Image::open(text(path)?).map_err(invalid)?)
    }
    fn velo_std_img_try_open(path) {
        io::fallible(Image::open(text(path)?),true,handle)
    }
    fn velo_std_img_svg(path,w,h) {
        handle(Image::from_svg(text(path)?,number(w)?,number(h)?).map_err(invalid)?)
    }
    fn velo_std_img_try_svg(path,w,h) {
        let (Ok(w),Ok(h)) = (u32::try_from(w),u32::try_from(h)) else {
            return err("invalid SVG dimensions");
        };
        io::fallible(Image::from_svg(text(path)?,w,h),true,handle)
    }
    fn velo_std_img_save(id,path) {
        lock(id)?.save(text(path)?).map_err(invalid)?;
        Ok(retain(id))
    }
    fn velo_std_img_try_save(id,path) {
        io::unit(lock(id)?.save(text(path)?))
    }
    fn velo_std_img_save_ico(id,path,sizes) {
        lock(id)?.save_ico(text(path)?,items(sizes)?).map_err(invalid)?;
        Ok(retain(id))
    }
    fn velo_std_img_try_save_ico(id,path,sizes) {
        io::unit(lock(id)?.save_ico(text(path)?,items(sizes)?))
    }
    fn velo_std_img_copy(id) {
        handle(lock(id)?.clone())
    }
    fn velo_std_img_width(id) {
        Ok(lock(id)?.width() as i64)
    }
    fn velo_std_img_height(id) {
        Ok(lock(id)?.height() as i64)
    }
    fn velo_std_img_resize(id,w,h,filter) {
        lock(id)?.resize(number(w)?,number(h)?,text(filter)?).map_err(invalid)?;
        Ok(retain(id))
    }
    fn velo_std_img_thumbnail(id,w,h) {
        lock(id)?.thumbnail(number(w)?,number(h)?).map_err(invalid)?;
        Ok(retain(id))
    }
    fn velo_std_img_crop(id,x,y,w,h) {
        lock(id)?.crop(number(x)?,number(y)?,number(w)?,number(h)?).map_err(invalid)?;
        Ok(retain(id))
    }
    fn velo_std_img_rotate(id,degrees) {
        lock(id)?.rotate(f64::from_bits(degrees as u64)).map_err(invalid)?;
        Ok(retain(id))
    }
    fn velo_std_img_flip_h(id) {
        lock(id)?.flip_h();
        Ok(retain(id))
    }
    fn velo_std_img_flip_v(id) {
        lock(id)?.flip_v();
        Ok(retain(id))
    }
    fn velo_std_img_paste(id,overlay,x,y) {
        let source = lock(overlay)?.clone();
        lock(id)?.paste(&source,number(x)?,number(y)?);
        Ok(retain(id))
    }
    fn velo_std_img_grayscale(id) {
        lock(id)?.grayscale();
        Ok(retain(id))
    }
    fn velo_std_img_blur(id,sigma) {
        lock(id)?.blur(float(sigma)).map_err(invalid)?;
        Ok(retain(id))
    }
    fn velo_std_img_sharpen(id) {
        lock(id)?.sharpen();
        Ok(retain(id))
    }
    fn velo_std_img_brightness(id,delta) {
        lock(id)?.brightness(number(delta)?);
        Ok(retain(id))
    }
    fn velo_std_img_contrast(id,percent) {
        lock(id)?.contrast(float(percent)).map_err(invalid)?;
        Ok(retain(id))
    }
    fn velo_std_img_invert(id) {
        lock(id)?.invert();
        Ok(retain(id))
    }
    fn velo_std_img_pixelate(id,block) {
        lock(id)?.pixelate(number(block)?).map_err(invalid)?;
        Ok(retain(id))
    }
    fn velo_std_img_draw_rect(id,x,y,w,h,color) {
        lock(id)?.draw_rect(number(x)?,number(y)?,number(w)?,number(h)?,number(color)?).map_err(invalid)?;
        Ok(retain(id))
    }
    fn velo_std_img_draw_circle(id,x,y,radius,color) {
        lock(id)?.draw_circle(number(x)?,number(y)?,number(radius)?,number(color)?).map_err(invalid)?;
        Ok(retain(id))
    }
    fn velo_std_img_draw_text(id,value,x,y,size,color,font) {
        lock(id)?.draw_text(text(value)?,number(x)?,number(y)?,number(size)?,number(color)?,text(font)?).map_err(invalid)?;
        Ok(retain(id))
    }
    fn velo_std_img_get_pixel(id,x,y) {
        Ok(lock(id)?.get_pixel(number(x)?,number(y)?).map_err(invalid)? as i64)
    }
    fn velo_std_img_set_pixel(id,x,y,color) {
        lock(id)?.set_pixel(number(x)?,number(y)?,number(color)?).map_err(invalid)?;
        Ok(retain(id))
    }
    fn velo_std_img_remove_color(id,key,tolerance) {
        lock(id)?.remove_color(text(key)?,number(tolerance)?).map_err(invalid)?;
        Ok(retain(id))
    }
    fn velo_std_img_split_grid(id,cols,rows) {
        split(lock(id)?.split_grid(number(cols)?,number(rows)?).map_err(invalid)?)
    }
    fn velo_std_img_pack(images,padding) {
        let ids = items(images)?;
        if ids.len() > 65536 { return Err(invalid("too many sprites")); }
        let snapshots = ids.iter().map(|&id| Ok(lock(id)?.clone())).collect::<Result<Vec<_>, RtError>>()?;
        handle(Image::pack_spritesheet(&snapshots,number(padding)?).map_err(invalid)?)
    }
    fn velo_std_img_frames_json(id) {
        string(lock(id)?.frames_json())
    }
}
