//! Cardio-style cadence challenge. Gameplay owns the clock, the VISE script owns the atlas.
use crate::sprite::{Canvas, Font, Pen, Hook, Sprite, OK, N_IN_DICT};
use std::sync::{Mutex, OnceLock, atomic::{AtomicBool,AtomicU32,AtomicU64,Ordering}};

pub const KEY: &str = "intimacy.rhythm_minigame";
static ENABLED: AtomicBool = AtomicBool::new(true);
const DURATION: f64 = 60.0;
const PASS: f64 = 45.0;
const SECOND_END: f64 = 0.87;
const TAPS: [usize; 6] = [2, 3, 2, 3, 4, 3];
const BOOST: f64 = 0.105;
const CENTERS: [f64; 6] = [0.47, 0.62, 0.39, 0.58, 0.73, 0.50];
const HALF: f64 = 0.145;

#[derive(Clone, Copy, Default)]
struct Round {
    started: bool,
    elapsed: f64,
    good: f64,
    level: f64,
    result_age: f64,
    rate: f64,
    multiplier: f64,
}

impl Round {
    fn target(self) -> usize { ((self.elapsed / 10.0) as usize).min(5) }
    fn accuracy(self) -> usize {
        if self.elapsed == 0.0 { return 0; }
        (100.0 * self.good / self.elapsed).clamp(0.0,100.0).floor() as usize
    }
    fn finished(self) -> bool { self.elapsed >= DURATION }
    fn won(self) -> bool { self.finished() && self.good >= PASS }
    fn sequence_complete(self) -> bool {
        self.won() && self.result_age >= SECOND_END
    }
    fn playback(self, base: f32) -> f32 {
        if !self.started || self.finished() { return base; }
        (base * self.multiplier as f32).clamp(0.4, 2.5)
    }

    fn advance(&mut self, dt: f64, tap: bool) -> bool {
        if self.finished() {
            self.result_age += dt;
            if !self.won() && self.result_age >= 4.0 { *self = Self::default(); }
        } else {
            if !self.started {
                if !tap { return false; }
                self.started = true;
                self.level = CENTERS[0] - BOOST * 0.5;
                self.multiplier = 1.0;
            }
            if tap { self.level = (self.level + BOOST).min(1.0); }
            // A tap adds one impulse to an exponentially weighted count (one-second time constant).
            // Smooth the requested speed separately so the pose never jumps on a button edge.
            self.rate = self.rate * (-dt).exp() + if tap { 1.0 } else { 0.0 };
            let target = TAPS[self.target()] as f64;
            let pace = 0.35 * target + 0.65 * self.rate.min(5.0);
            let desired = (0.32 + pace * 0.285).clamp(0.55, 1.65);
            self.multiplier += (desired-self.multiplier) * (1.0 - (-dt/0.45).exp());
            // Integrate only the fraction inside the band, including frames crossing a target change.
            let end = (self.elapsed + dt).min(DURATION);
            while self.elapsed < end {
                let idx = self.target();
                let next = end.min(10.0 * (idx+1) as f64);
                let step = next - self.elapsed;
                let center = CENTERS[idx];
                // At the requested cadence the marker settles at the new centre.
                // A constant decay would leave a player tapping perfectly stuck in the old zone.
                let decay = (BOOST * TAPS[idx] as f64 + 0.85 * (self.level-center-BOOST*0.5)).max(0.06);
                let enter = ((self.level - center - HALF) / decay).max(0.0);
                let leave = ((self.level - center + HALF) / decay).min(step);
                self.good += (leave - enter).max(0.0);
                self.level = (self.level - step * decay).max(0.0);
                self.elapsed = next;
            }
        }
        // Release first, even if a manual burst was already in progress. Both
        // presses use the normal emitter; each ends before its next 0.55 s pulse.
        self.won() && ((0.10..0.32).contains(&self.result_age)
            || (0.65..SECOND_END).contains(&self.result_age))
    }
}

#[derive(Default)]
struct State { round: Round, updated: u64, visible: bool }
static GAME: OnceLock<Mutex<State>> = OnceLock::new();
fn state() -> &'static Mutex<State> { GAME.get_or_init(|| Mutex::new(State::default())) }
pub fn enabled() -> bool { ENABLED.load(Ordering::Acquire) }
pub fn reset() { if let Ok(mut s) = state().lock() { *s = State::default(); } }
pub fn set_enabled(on: bool) {
    if ENABLED.swap(on, Ordering::AcqRel) != on { reset(); }
}

pub fn playback(base: f32) -> f32 {
    if !enabled() { return base; }
    state().lock().map_or(base, |s| if s.visible { s.round.playback(base) } else { base })
}

#[derive(Default)]
pub struct Output {
    pub emit: bool,
    pub sequence_complete: bool,
}

pub fn tick(now: u64, dt: f32, input: bool, tap: bool, manual: bool) -> Output {
    if !enabled() { return Output { emit: manual, ..Default::default() }; }
    let Ok(mut s) = state().lock() else { return Output::default() };
    s.visible = input;
    s.updated = now;
    if !input || !dt.is_finite() { return Output::default(); }
    let auto = s.round.advance(f64::from(dt.clamp(0.0,0.1)),tap);
    // Keep ownership through the final drips so a held key cannot start a third burst.
    Output {
        emit: if s.round.won() { auto && crate::climax_fluid_probe::enabled() } else { manual },
        sequence_complete: s.round.sequence_complete(),
    }
}

// Static faces, button caps, outlined text and quarter arcs share one VISE texture.
const NAME: &str = "visf.rhythm";
const WHITE: [u8;3] = [251,249,250];
const PINK: [u8;3] = [255,177,215];
const MINT: [u8;3] = [90,235,199];
const DARK: [u8;3] = [28,25,32];
const WORDS: [&str; 12] = ["TAP LEFT SHIFT", "TAP CROSS / A", "TIME LEFT", "IN RANGE", "GOAL 75%", "SUCCESS", "TRY AGAIN", "TAP CROSS", "TAP A", "2 / SEC", "3 / SEC", "4 / SEC"];
const WIDTH:f32=768.0;
const HEIGHT:f32=1280.0;
const STEPS:usize=24;
fn label_rect(i:usize)->[f32;4] {
    [(i%4) as f32*160.0,128.0+(i/4) as f32*28.0,160.0,28.0]
}

// Condense horizontally, retaining the font's vertical weight and anti-aliasing.
fn caption(c:&mut Canvas, ink:crate::sprite::Ink, x:f32,y:f32,limit:f32,radius:i32,color:[u8;3]) {
    let w=((ink.w as f32*0.74).round() as usize).min((limit*2.0) as usize).max(1);
    let mut cover=Vec::with_capacity(w*ink.h);
    for row in ink.cover.chunks_exact(ink.w) {
        for j in 0..w {
            let at=(j as f32+0.5)*ink.w as f32/w as f32-0.5;
            let k=at as usize;
            cover.push((row[k] as f32*(1.0-at.fract())+row[(k+1).min(ink.w-1)] as f32*at.fract()).round() as u8);
        }
    }
    let ink=crate::sprite::Ink{w,h:ink.h,cover};
    let x=x-ink.units()/2.0;
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx*dx+dy*dy<=radius*radius && radius>0 {
                c.text(&ink,x+dx as f32*0.5,y+dy as f32*0.5,[15,13,16]);
            }
        }
    }
    c.text(&ink,x,y,color);
}

// Clockwise from twelve o'clock. Both the target and the live edge use this scale.
fn phase(x:f32,y:f32)->f64 {
    f64::from(x).atan2(f64::from(-y)).rem_euclid(std::f64::consts::TAU)/std::f64::consts::TAU
}
fn quadrant(q:usize)->(f32,f32) {
    [(30.,-30.),(30.,30.),(-30.,30.),(-30.,-30.)][q]
}
fn tile(q:usize,count:usize)->(f32,f32) {
    let i=q*STEPS+count-1;
    ((i%12) as f32*64.+2.,258.+(i/12) as f32*64.)
}
fn paint() -> Result<Canvas,String> {
    let mut c = Canvas::new(WIDTH,HEIGHT);
    let pen=Pen::new(&[Font::new("Bahnschrift",20.,700),Font::new("Bahnschrift",32.,700),
        Font::new("Bahnschrift",14.,700),Font::new("Bahnschrift",25.,700),
        Font::new(crate::sprite::chinese_now().unwrap_or("Bahnschrift"),20.,700)])?;
    for y in 0..256 {
        for x in 0..256 {
            let (dx,dy)=(x as f32*0.5-63.75,y as f32*0.5-63.75);
            let d=dx.hypot(dy);
            let track=((57.25-d).min(d-38.75)*2.).clamp(0.,1.);
            let rim=((2.25-(d-59.).abs())*2.).clamp(0.,1.);
            if track==0. && rim==0. {continue;}
            let t=phase(dx,dy);
            for (i,center) in CENTERS.iter().enumerate() {
                let (color,a)=if !(41.0..55.0).contains(&d) {
                    ([38,29,39],0.86)
                } else {([60,37,51],0.65)};
                c.blend(i*256+x,y,color,a*track);
                if (t-center).abs()<=HALF {
                    c.blend(i*256+x,y,[255,165,208],rim);
                }
            }
        }
    }
    // Up to four draws per frame, regardless of fill. Two units of padding prevent bleed.
    for q in 0..4 {
        let (cx,cy)=quadrant(q);
        for y in 0..120 {
            for x in 0..120 {
                let (dx,dy)=(cx+x as f32*0.5-29.75,cy+y as f32*0.5-29.75);
                let a=((7.25-(dx.hypot(dy)-48.0).abs())*2.).clamp(0.,1.);
                if a==0. {continue;}
                let first=(phase(dx,dy)*4.*STEPS as f64) as usize%STEPS+1;
                for n in first..=STEPS {
                    let (u,v)=tile(q,n);
                    c.blend((u*2.) as usize+x,(v*2.) as usize+y,PINK,a);
                    c.blend((u*2.) as usize+x,(v*2.) as usize+y+1024,WHITE,a);
                }
            }
        }
    }
    for (i,word) in WORDS.iter().enumerate() {
        let [u,v,w,h]=label_rect(i);
        let word=crate::lang::text(crate::lang::Way::Painted,word);
        caption(&mut c,pen.ink(&word,4)?,u+w/2.,v+h/2.,154.,2,match i {4|6=>PINK,5=>MINT,_=>WHITE});
    }
    for (i,ch) in "0123456789%s".chars().enumerate() {
        caption(&mut c,pen.ink(&ch.to_string(),1)?,i as f32*24.+12.,234.,19.,3,WHITE);
    }
    for i in 0..3 {
        let x=662.+i as f32*42.;
        c.round_box(x-20.,152.,40.,40.,20.,DARK,1.);
        c.round_box(x-17.5,154.5,35.,35.,17.5,WHITE,1.);
        match i {
            0=>caption(&mut c,pen.ink("SHIFT",2)?,x,172.,30.,0,DARK),
            1=>caption(&mut c,pen.ink("A",3)?,x,172.,20.,0,DARK),
            _=>for j in -17..=17 {
                let t=j as f32*0.5;
                for sign in [-1.,1.] {
                    c.round_box(x+t-1.8,170.2+sign*t,3.6,3.6,1.8,DARK,1.);
                }
            }
        }
    }
    Ok(c)
}
/// `lang::stamp` and the picture in that language: it is big, so only one is kept.
static ATLAS: Mutex<Option<(u32,Result<Canvas,String>)>> = Mutex::new(None);
/// The same for what VISE has.
static HANDLE_LANG: AtomicU32 = AtomicU32::new(0);
static HANDLE: AtomicU64 = AtomicU64::new(0);
static LAST: AtomicU64 = AtomicU64::new(0);
static RETRY: AtomicU64 = AtomicU64::new(0);

fn texture(now:u64)->Option<u64> {
    let key=HANDLE.load(Ordering::Acquire);
    let lang=crate::lang::stamp();
    if key!=0 {
        if HANDLE_LANG.load(Ordering::Acquire)==lang { return Some(key); }
        // The words are in another language: that picture goes once the game is done with it.
        if now.saturating_sub(LAST.load(Ordering::Relaxed))>500 { give_back(now,key); }
        return None;
    }
    if now<RETRY.load(Ordering::Relaxed) {return None;}
    RETRY.store(now+500,Ordering::Relaxed);
    let (ctx,put)=crate::vise_phone::picture_api()?;
    let mut atlas=ATLAS.lock().unwrap_or_else(|e|e.into_inner());
    if atlas.as_ref().is_none_or(|a|a.0!=lang) { *atlas=Some((lang,paint())); }
    let c=atlas.as_ref()?.1.as_ref().ok()?;
    let mut key=0;
    let status=unsafe { put(ctx as *mut _, c"visf.rhythm".as_ptr(),c.w as u32,c.h as u32,c.px.as_ptr(),c.px.len(),&mut key) };
    if status!=OK || key==0 {return None;}
    HANDLE_LANG.store(lang,Ordering::Release);
    HANDLE.store(key,Ordering::Release);
    Some(key)
}

// Asked again after a while when VISE does not take it back.
fn give_back(now:u64,key:u64) {
    if let Some((ctx,release))=crate::vise_phone::picture_release_api() {
        LAST.store(now,Ordering::Relaxed);
        let status=unsafe{release(ctx as *mut _,key)};
        if status==OK || status==crate::sprite::NOT_FOUND { HANDLE.store(0,Ordering::Release); }
    } else if HANDLE_LANG.load(Ordering::Acquire)!=crate::lang::stamp() {
        // An older VISE keeps it: the next one goes in the same place.
        HANDLE.store(0,Ordering::Release);
    }
}

pub fn draw(hook:&Hook,now:u64)->u32 {
    let snapshot=state().try_lock().ok().and_then(|s|
        (s.visible && now.saturating_sub(s.updated)<500).then_some(s.round));
    let Some(r)=snapshot.filter(|_|enabled() && crate::is_scene_active()) else {
        let key=HANDLE.load(Ordering::Acquire);
        if key!=0 && now.saturating_sub(LAST.load(Ordering::Relaxed))>500 { give_back(now,key); }
        return 50;
    };
    if crate::rva::is_game_paused() || crate::rva::is_cellphone_active() || crate::native_ui::is_modal_open() {return 0;}
    let Some(key)=texture(now) else {return 50;};
    LAST.store(now,Ordering::Relaxed);
    if hook.native(N_IN_DICT,&[key,crate::math::joaat32(NAME) as u64]).is_none_or(|v|v&255==0) {return 0;}
    let width=crate::talk_ui::screen_w(hook);
    let part=|u:f32,v:f32,w:f32,h:f32,x:f32,y:f32,dw:f32,dh:f32| {
        let sprite=Sprite{at:[0.5+x/width,y/1080.0,dw/width,dh/1080.0],
            uv:[u/WIDTH,v/HEIGHT,(u+w)/WIDTH,(v+h)/HEIGHT]};
        hook.draw(key,NAME,&sprite,1.0);
    };
    let button=if crate::is_kbm_input_active(){0}else if crate::gamepad::cross_prompt(){2}else{1};
    layout(r,button,part);
    0
}

fn layout(r:Round,button:usize,part:impl Fn(f32,f32,f32,f32,f32,f32,f32,f32)) {
    let word=|i:usize,x:f32,y:f32| {
        let [u,v,w,h]=label_rect(i);
        part(u,v,w,h,x,y,w,h);
    };
    if !r.started {
        word(if button==0 {0}else{1},-61.,896.);
        word(4,77.,896.);
        return;
    }
    part(r.target() as f32*128.,0.,128.,128.,0.,850.,128.,128.);
    // The bar starts at twelve. Its length follows the live cadence, not the target width.
    let in_range=(r.level-CENTERS[r.target()]).abs()<=HALF;
    let fill=(r.level.clamp(0.,1.)*(4*STEPS) as f64).round() as usize;
    for q in 0..4 {
        let count=fill.saturating_sub(q*STEPS).min(STEPS);
        if count==0 {break;}
        let (u,v)=tile(q,count);
        let (x,y)=quadrant(q);
        part(u,if in_range {v}else{v+512.},60.,60.,x,850.+y,60.,60.);
    }
    part(641.+42.*button as f32,151.,42.,42.,0.,850.,42.,42.);
    word(7+TAPS[r.target()],0.,930.);
    word(2,-135.,833.);
    word(3,135.,833.);
    for (x,n,suffix) in [(-135.,(DURATION-r.elapsed).ceil() as usize,11),(135.,r.accuracy(),10)] {
        let digits=[1,n/10%10,n%10,suffix];
        let digits=&digits[usize::from(n!=100)..];
        for (i,d) in digits.iter().enumerate() {
            let dx=(i as f32-(digits.len()-1) as f32*0.5)*17.;
            part(*d as f32*24.,216.,24.,36.,x+dx,862.,24.,36.);
        }
    }
    word(if !r.finished(){4}else if r.won(){5}else{6},0.,954.);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn idle_waits_and_holding_does_not_count_as_repeated_presses() {
        let mut r=Round::default();
        for _ in 0..100 {r.advance(0.1,false);}
        assert!(!r.started);
        r.advance(0.01,true);
        for _ in 0..600 {assert!(!r.advance(0.1,false));}
        assert!(r.finished() && !r.won());
    }
    #[test]
    fn exactly_two_separate_presses_at_75_percent_and_none_below() {
        for fps in [10, 20, 30, 60, 144] {
            for (good,count) in [(44.999,0),(45.0,2),(59.0,2)] {
                let mut r=Round{started:true,elapsed:59.95,good,..Default::default()};
                assert!(!r.advance(0.1,false));
                assert_eq!(r.won(), count==2);
                let mut previous=false;
                let mut presses=0;
                let mut duration=0.0;
                for _ in 0..5*fps {
                    let held=r.advance(1.0/fps as f64,false);
                    if held && !previous {presses+=1;}
                    if held {
                        duration+=1.0/fps as f64;
                        assert!(duration<0.55);
                    } else {duration=0.0;}
                    if r.sequence_complete() {
                        assert_eq!(presses,2);
                        assert!(!held);
                    }
                    previous=held;
                }
                assert_eq!(presses,count);
                assert_eq!(r.sequence_complete(),count==2);
                assert_eq!(r.started,count==2);
            }
        }
    }

    #[test]
    fn attainable_at_different_frame_rates() {
        for fps in [20,30,60,144] {
            let mut r=Round::default();
            for _ in 0..fps*60+1 {
                let tap=r.level<CENTERS[r.target()]-0.055;
                r.advance(1.0/fps as f64,tap);
            }
            assert!(r.won() && r.accuracy()>=90);
        }
    }
    #[test]
    fn playback_tracks_taps_without_changing_the_base() {
        let run = |start, period| {
            let mut r = Round { started:true, elapsed:start, multiplier:1.0, ..Default::default() };
            for i in 0..480 { r.advance(1.0/60.0, i % period == 0); }
            r
        };
        let slow = run(0.0,30);
        let fast = run(40.0,15);
        assert!(fast.playback(1.0) > slow.playback(1.0) + 0.35);
        assert!(fast.playback(1.0) > run(40.0,60).playback(1.0));
        assert_eq!(fast.playback(2.5), 2.5);
        assert_eq!(slow.playback(0.4), 0.4);
        assert_eq!(Round{elapsed:60.0,..fast}.playback(1.3),1.3);
        assert_eq!(Round::default().playback(1.3),1.3);
    }

    #[test]
    fn following_only_the_displayed_rate_passes_at_each_frame_rate() {
        for fps in [20,30,60,144] {
            let mut r = Round::default();
            let mut due = 0.0;
            for i in 0..=60*fps {
                let tap = i as f64 / fps as f64 + 1e-8 >= due;
                if tap { due += 1.0 / TAPS[((i/(10*fps)) as usize).min(5)] as f64; }
                r.advance(1.0/fps as f64,tap);
            }
            assert!(r.won() && r.accuracy()>=90, "fps={fps}, score={}",r.accuracy());
        }
    }

    #[test]
    fn taps_change_inner_length_without_moving_the_target() {
        use std::cell::Cell;
        let measure=|level| {
            let face=Cell::new(None);
            let steps=Cell::new(0);
            let r=Round{started:true,level,..Default::default()};
            layout(r,0,|u,v,w,_,_,_,_,_| {
                if w==128. {face.set(Some(u));}
                if w==60. {
                    assert_eq!(v<768.,(level-CENTERS[0]).abs()<=HALF);
                    let n=((v as usize-258)%512/64*12+(u as usize-2)/64)%STEPS+1;
                    steps.set(steps.get()+n);
                }
            });
            assert_eq!(face.get(),Some(0.));
            steps.get()
        };
        for i in 0..=96 {assert_eq!(measure(i as f64/96.),i);}
        assert_eq!(phase(0.,-1.),0.);
        assert_eq!(phase(1.,0.),0.25);
        assert_eq!(phase(0.,1.),0.5);
        assert_eq!(phase(-1.,0.),0.75);
    }

    #[test]
    fn atlas_fits() {
        let c=paint().unwrap();
        assert_eq!((c.w,c.h),(1536,2560));
        let alpha=|x:usize,y:usize|c.px[(y*c.w+x)*4+3];
        for i in 0..CENTERS.len() {
            assert_eq!(alpha(i*256+128,128),0);
        }
        for i in 0..WORDS.len() {
            let [u,v,w,h]=label_rect(i).map(|a| (a*2.0) as usize);
            assert!(v>=256 && v+h<=432 && u+w<=c.w);
            assert!((v..v+h).any(|y|(u..u+w).any(|x|alpha(x,y)>0)));
        }
        assert_eq!(alpha(940,470),0);
        for button in 0..3 {
            for n in 0..=96 {
                let r=Round{started:true,level:n as f64/96.,elapsed:n as f64*0.625,..Default::default()};
                layout(r,button,|u,v,w,h,_,_,_,_| {
                    assert!(u>=0. && v>=0. && u+w<=WIDTH && v+h<=HEIGHT);
                });
            }
        }
        if let Some(path)=std::env::var_os("VISF_RHYTHM_PREVIEW") {
            let frame=std::cell::RefCell::new(Canvas::new(1200.,240.));
            for button in 0..3 {
                let r=Round{started:true,level:[0.21,0.47,0.69][button],elapsed:5.,good:4.1,..Default::default()};
                layout(r,button,|u,v,w,h,x,y,_,_| {
                    let mut out=frame.borrow_mut();
                    let left=((200.+400.*button as f32+x-w/2.)*2.) as usize;
                    let top=((y-750.-h/2.)*2.) as usize;
                    for j in 0..(2.*h) as usize {
                        for i in 0..(2.*w) as usize {
                            let at=4*((j+(2.*v) as usize)*c.w+i+(2.*u) as usize);
                            let p=&c.px[at..at+4];
                            out.blend(left+i,top+j,[p[0],p[1],p[2]],p[3] as f32/255.);
                        }
                    }
                });
            }
            let c=frame.into_inner();
            let rgb: Vec<u8>=c.px.chunks_exact(4).flat_map(|p| {
                let a=p[3] as f32/255.0;
                [p[0],p[1],p[2]].map(|v| (v as f32*a+132.0*(1.0-a)) as u8)
            }).collect();
            std::fs::write(path,crate::sprite::png(c.w,c.h,&rgb)).unwrap();
        }
    }
}
