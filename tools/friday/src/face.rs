//! 视频电话里助手的样子：界面上那个立体的波浪环，按它这会儿在干什么换姿势（在想、在听、在说、读、写、跑命令、上网……）。
//! 姿势、颜色、灯和界面里的是同一套（edith.build 的 src/shapes.rs，那边在显卡上算；这里多半是没显卡的服务器，用 CPU 算），改了两边一起改。
//! 做法：环的表面按「绕一圈的角度 × 管子一圈的角度」铺成网格，转好、投到画面上，一个三角一个三角填，每个点照一次光。

use std::f32::consts::{PI, TAU};

/// 环那一块多大（占画面宽的几成）：长屏手机铺满时左右各裁掉一成，声音最大时也得在里面
const SIDE: f32 = 0.73;
/// 一个像素里取的四个点：横的、竖的各错开，近乎平的、近乎直的边也一级一级过去
const SPOTS: [(f32, f32); 4] = [(0.375, 0.125), (0.875, 0.375), (0.125, 0.625), (0.625, 0.875)];

/// 次序和界面里的一样
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    Think,
    Read,
    Write,
    Run,
    Search,
    Web,
    /// 在说
    Say,
    Team,
    Wait,
    Hear,
    Fail,
    Image,
    Tool,
    Memory,
    Folder,
    Clock,
    Key,
    /// 闲着，等你开口
    Home,
}

/// 这个工具是哪一类（同界面的 of_tool）
pub fn of_tool(name: &str) -> Shape {
    let (owner, action) = name.split_once("__").unwrap_or(("", name));
    if !owner.is_empty() && !owner.starts_with("friday") {
        return Shape::Tool;
    }
    match action {
        "read_file" | "read_history" | "read_agent_log" | "use_skill" | "list_sessions" | "read_session" => Shape::Read,
        "write_file" | "edit_file" => Shape::Write,
        "list_directory" => Shape::Folder,
        "find_files" | "search_files" | "search_keywords" | "web_search" => Shape::Search,
        "run_shell" | "run_in_terminal" | "read_terminal" | "close_terminal" => Shape::Run,
        "fetch_url" => Shape::Web,
        _ if action.starts_with("browser") => Shape::Web,
        "delegate_task" | "run_parallel_tasks" | "run_workflow" | "rework_agent" | "message_agent" | "create_session"
        | "send_to_session" | "manage_session" => Shape::Team,
        "save_memory" | "search_memory" => Shape::Memory,
        "generate_image" | "generate_video" => Shape::Image,
        "get_current_time" | "loop" => Shape::Clock,
        "send_voice" | "voiceprint" | "call_user" => Shape::Hear,
        "ask_user" => Shape::Wait,
        "request_secret" => Shape::Key,
        _ => Shape::Tool,
    }
}

/// 环的一个姿势：离中心多远、多粗，外沿 7 瓣、3 瓣、4 瓣、2 瓣起伏多大，马鞍形的翘、花瓣往前收，横竖压多扁、挪到哪，
/// 一边鼓出来的包、花瓣各跳各的、往后仰、歪；自转、左右翻多快；侧身侧多少（0 正对着，1 大幅度地转过来）
#[derive(Clone, Copy)]
struct Body {
    ring: f32,
    thick: f32,
    seven: f32,
    three: f32,
    four: f32,
    two: f32,
    saddle: f32,
    cup: f32,
    size: [f32; 2],
    shift: [f32; 2],
    lump: f32,
    hop: f32,
    lean: f32,
    tilt: f32,
    sway: f32,
}

const BODY: Body = Body {
    ring: 0.55,
    thick: 0.160,
    seven: 0.036,
    three: 0.006,
    four: 0.0,
    two: 0.0,
    saddle: 0.0,
    cup: 0.0,
    size: [1.0; 2],
    shift: [0.0; 2],
    lump: 0.0,
    hop: 0.0,
    lean: 0.0,
    tilt: 0.0,
    sway: 0.35,
};

/// t：几秒了；loud：这会儿的音量（0–1，在说是它的，在听是你的）
fn pose(shape: Shape, t: f32, loud: f32) -> Body {
    let (three, base) = (0.0, BODY);
    match shape {
        Shape::Think => {
            let breath = 0.026 * (t * 2.6).sin();
            Body { ring: 0.55 + breath, thick: 0.160 - 0.6 * breath, sway: 0.6, ..base }
        }
        Shape::Read => Body { thick: 0.155, seven: 0.014, three, size: [1.0, 0.56], shift: [0.11 * (t * 2.4).sin(), 0.0], ..base },
        Shape::Write => Body {
            ring: 0.50,
            thick: 0.150,
            seven: 0.012,
            three,
            two: 0.03,
            size: [1.12, 0.62],
            shift: [0.11 * (t * 7.0).sin(), 0.05 * (t * 14.0).sin()],
            lean: 0.10,
            tilt: 0.75,
            ..base
        },
        Shape::Run => Body { ring: 0.50, seven: 0.056, three, ..base },
        Shape::Search => {
            Body { ring: 0.68, thick: 0.085, seven: 0.008, three, shift: [0.10 * (t * 3.0).cos(), 0.10 * (t * 3.0).sin()], ..base }
        }
        Shape::Web => Body { ring: 0.58, thick: 0.140, seven: 0.020, three, ..base },
        // 波纹沿着环走，声音越大走得越高、环撑得越开
        Shape::Say => Body { ring: 0.52 + 0.09 * loud, thick: 0.155 + 0.02 * loud, seven: 0.024, hop: 0.018 + 0.075 * loud, ..base },
        Shape::Team => Body { ring: 0.45, thick: 0.180, seven: 0.0, three: 0.072, ..base },
        Shape::Wait => {
            let up = (t * 3.2).sin().abs();
            let land = 1.0 - smooth(0.0, 0.35, up);
            let size = [1.0 + 0.07 * land, 1.0 - 0.14 * land];
            Body { ring: 0.54, thick: 0.150, seven: 0.0, three, size, shift: [0.0, 0.12 * up - 0.05], ..base }
        }
        // 凑近了听：往前倾，你声音越大花瓣跳得越高
        Shape::Hear => {
            Body { ring: 0.48, thick: 0.165, seven: 0.030, three, cup: 0.30, hop: 0.012 + 0.065 * loud, lean: -0.25, sway: 0.15, ..base }
        }
        Shape::Fail => Body {
            ring: 0.53,
            thick: 0.115,
            seven: 0.014,
            three: 0.026,
            two: 0.02,
            saddle: 0.16,
            size: [1.02, 0.66],
            shift: [0.0, -0.16],
            tilt: -0.28,
            ..base
        },
        Shape::Image => Body { ring: 0.48, thick: 0.165, seven: 0.052, three, cup: 0.40 + 0.40 * (t * 2.0).sin(), ..base },
        Shape::Tool => Body { ring: 0.49, thick: 0.165, seven: 0.0, three, four: 0.050, ..base },
        Shape::Memory => Body { ring: 0.56, thick: 0.130, seven: 0.012, three, saddle: 0.24 + 0.16 * (t * 2.4).sin(), ..base },
        Shape::Folder => Body { seven: 0.020, lean: 0.72 + 0.36 * (t * 2.4).sin(), ..base },
        Shape::Clock => Body { ring: 0.57, thick: 0.105, seven: 0.0, three, lump: 0.080, ..base },
        Shape::Key => {
            let tilt = 0.6 + 0.6 * (t * 2.6).sin();
            Body { ring: 0.46, thick: 0.155, seven: 0.0, three, two: 0.070, size: [1.0, 0.80], tilt, ..base }
        }
        Shape::Home => {
            let breath = 0.016 * (t * 1.3).sin();
            Body { ring: 0.55 + breath, thick: 0.160 - 0.6 * breath, hop: 0.012, saddle: 0.13 * (t * 0.9).sin(), sway: 1.0, ..base }
        }
    }
}

/// 一秒转多少（弧度）：环自己转、整个左右翻
fn speed(shape: Shape) -> [f32; 2] {
    match shape {
        Shape::Think => [0.9, 0.0],
        Shape::Run => [2.6, 0.0],
        Shape::Web => [0.5, 2.2],
        Shape::Team => [1.8, 0.0],
        Shape::Tool => [0.4, 1.2],
        Shape::Say => [1.5, 0.0],
        Shape::Clock => [-2.6, 0.0],
        Shape::Home => [0.5, 0.0],
        Shape::Wait | Shape::Key => [0.0, 0.0],
        _ => [0.4, 0.0],
    }
}

fn mix(a: f32, b: f32, m: f32) -> f32 {
    a + (b - a) * m
}

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let x = ((x - from) / (to - from)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn blend(a: Body, b: Body, m: f32) -> Body {
    Body {
        ring: mix(a.ring, b.ring, m),
        thick: mix(a.thick, b.thick, m),
        seven: mix(a.seven, b.seven, m),
        three: mix(a.three, b.three, m),
        four: mix(a.four, b.four, m),
        two: mix(a.two, b.two, m),
        saddle: mix(a.saddle, b.saddle, m),
        cup: mix(a.cup, b.cup, m),
        size: [mix(a.size[0], b.size[0], m), mix(a.size[1], b.size[1], m)],
        shift: [mix(a.shift[0], b.shift[0], m), mix(a.shift[1], b.shift[1], m)],
        lump: mix(a.lump, b.lump, m),
        hop: mix(a.hop, b.hop, m),
        lean: mix(a.lean, b.lean, m),
        tilt: mix(a.tilt, b.tilt, m),
        sway: mix(a.sway, b.sway, m),
    }
}

type Three = [f32; 3];

fn turn([x, y]: [f32; 2], angle: f32) -> [f32; 2] {
    let (s, c) = angle.sin_cos();
    [c * x + s * y, c * y - s * x]
}

fn add(a: Three, b: Three, k: f32) -> Three {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}

fn dot(a: Three, b: Three) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Three, b: Three) -> Three {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(a: Three) -> Three {
    let long = dot(a, a).sqrt().max(1e-9);
    [a[0] / long, a[1] / long, a[2] / long]
}

fn blend3(a: Three, b: Three, m: f32) -> Three {
    [mix(a[0], b[0], m), mix(a[1], b[1], m), mix(a[2], b[2], m)]
}

fn rgb(hex: u32) -> Three {
    [16, 8, 0].map(|shift| ((hex >> shift & 255) as f32 / 255.0).powf(2.2))
}

/// 管子在这个角度多粗。a：跟着环转的角度，on：不跟着转的
fn radius(b: &Body, a: f32, on: f32, t: f32) -> f32 {
    let c7 = (7.0 * a).cos();
    let petal = c7 - 0.09 * (2.0 * c7 * c7 - 1.0);
    let mut r = b.thick + b.seven * petal;
    if b.three != 0.0 {
        r += b.three * (3.0 * a + 0.6).cos();
    }
    if b.four != 0.0 {
        r += b.four * (4.0 * a).cos();
    }
    if b.two != 0.0 {
        r += b.two * (2.0 * on).cos();
    }
    if b.lump != 0.0 {
        r += b.lump * ((0.5 + 0.5 * (a - PI / 2.0).cos()).powi(4) * 1.6 - 0.4);
    }
    if b.hop != 0.0 {
        r += b.hop * petal * (t * 6.0 + 2.0 * a).sin();
    }
    r.max(0.03)
}

/// 厚薄一圈都一样，只有外沿在起伏
fn flat(b: &Body, r: f32) -> f32 {
    r / (0.55 * b.thick + 0.33 * r)
}

/// 离表面多远（凹进去的地方暗一点要用）；q 是环自己的坐标
fn away(b: &Body, q: Three, spin: f32, t: f32) -> f32 {
    let (far, on) = ((q[0] * q[0] + q[1] * q[1]).sqrt(), q[1].atan2(q[0]));
    let a = on - spin + 0.45 * q[2];
    let r = radius(b, a, on, t);
    let z = q[2] - b.saddle * (2.0 * a).sin() * far - b.cup * (far - 0.55);
    let k = flat(b, r);
    ((far - b.ring - r).hypot(z * k) - r) / k.max(1.0) * 0.62 * b.size[0].min(b.size[1])
}

/// 环自己的坐标 ↔ 摆好的（压扁、歪、后仰、挪开）
fn placed(b: &Body, q: Three) -> Three {
    let [x, y] = turn([q[0] * b.size[0], q[1] * b.size[1]], -b.tilt);
    let [y, z] = turn([y, q[2]], -b.lean);
    [x + b.shift[0], y + b.shift[1], z]
}

fn local(b: &Body, p: Three) -> Three {
    let [y, z] = turn([p[1] - b.shift[1], p[2]], b.lean);
    let [x, y] = turn([p[0] - b.shift[0], y], b.tilt);
    [x / b.size[0], y / b.size[1], z]
}

/// 沿一圈紫、绿、浅紫、粉、蓝
fn hue(colors: &[Three; 5], a: f32) -> Three {
    let mut own = colors[0];
    for (color, from, to) in [(1, 0.0, 0.28), (2, 0.28, 0.40), (3, 0.40, 0.53), (4, 0.53, 0.77), (0, 0.77, 1.0)] {
        own = blend3(own, colors[color], smooth(from, to, a));
    }
    own
}

/// 网格：绕一圈几段、管子一圈几段
const AROUND: usize = 168;
const TUBE: usize = 36;

#[derive(Clone, Copy, Default)]
struct Point {
    /// 画面上的位置（像素），越大越近
    at: Three,
    normal: Three,
    /// 染好、算好凹凸的底色
    color: Three,
    hollow: f32,
}

/// 灯：左上一扇窗、右边一条细灯
struct Lamps {
    window: Three,
    across: Three,
    up: Three,
    strip: Three,
}

pub struct Face {
    from: Shape,
    to: Shape,
    /// 什么时候开始变的、那一刻转到哪、翻到哪
    turned: f32,
    spin: f32,
    flip: f32,
    loud: f32,
    lamps: Lamps,
    colors: [Three; 5],
    warm: [Three; 2],
    red: [Three; 2],
    mesh: Vec<Point>,
    width: usize,
    height: usize,
    threads: usize,
    /// 每个像素四个点：多远、什么颜色（屏幕上的亮度）
    depth: Vec<f32>,
    light: Vec<[u8; 3]>,
    /// 光的强弱 → 屏幕上的亮度
    gamma: Vec<u8>,
}

/// 变过去要多久（秒）
const TURN: f32 = 0.6;
/// 底是纯黑的：有的客户端不裁边、四周留黑，接得上就看不出画面有边
const GROUND: (u8, u8, u8) = (16, 128, 128);

impl Face {
    /// 宽高要是偶数，竖着的；threads：几条线程一起画
    pub fn new(width: usize, height: usize, threads: usize) -> Face {
        let window = unit([-0.42, 0.72, 0.55]);
        let across = unit(cross([0.0, 1.0, 0.0], window));
        Face {
            from: Shape::Home,
            to: Shape::Home,
            turned: -9.0,
            spin: 0.0,
            flip: 0.0,
            loud: 0.0,
            lamps: Lamps { window, across, up: cross(window, across), strip: unit([0.90, -0.12, 0.22]) },
            colors: [0x7A50FF, 0x12D0B0, 0x9A8CFF, 0xFF3D95, 0x2492FF].map(rgb),
            warm: [0xFF7A12, 0xFFC02B].map(rgb),
            red: [0xC81E2C, 0xFF5A52].map(rgb),
            mesh: Vec::new(),
            width,
            height,
            threads,
            depth: Vec::new(),
            light: Vec::new(),
            gamma: (0..=1024).map(|step| ((step as f32 / 1024.0).powf(1.0 / 2.2) * 255.0 + 0.5) as u8).collect(),
        }
    }

    /// 换个大小接着画，姿势不断
    pub fn resize(&mut self, width: usize, height: usize) {
        (self.width, self.height) = (width, height);
    }

    /// 中间画环的那几行，上下都是空的
    fn tall(&self) -> usize {
        self.width * 6 / 5
    }

    /// 这一刻转到哪、翻到哪：从开始变那一刻接着转，快慢慢慢换过去
    fn turning(&self, now: f32) -> (f32, f32) {
        let dt = (now - self.turned).max(0.0);
        let ([a, x], [b, y]) = (speed(self.from), speed(self.to));
        let slip = 0.2 * (1.0 - (-dt / 0.2).exp());
        let flip = if y == 0.0 { self.flip + (x - y) * slip } else { self.flip + y * dt + (x - y) * slip };
        (self.spin + b * dt + (a - b) * slip, flip)
    }

    /// 画一帧。now：接通了几秒；loud：音量（0–1）；out：I420
    pub fn draw(&mut self, shape: Shape, now: f32, loud: f32, out: &mut Vec<u8>) {
        // 变到一半不改主意：变完了再去下一个，不会跳
        if self.to != shape && now >= self.turned + TURN {
            let (spin, flip) = self.turning(now);
            // 翻的停下来时转回正面
            let flip = if speed(self.to)[1] == 0.0 { 0.0 } else { (flip + PI).rem_euclid(TAU) - PI };
            (self.spin, self.flip) = (spin % TAU, flip);
            (self.from, self.to, self.turned) = (self.to, shape, now);
        }
        // 起得快、落得慢
        self.loud += (loud.clamp(0.0, 1.0) - self.loud) * if loud > self.loud { 0.55 } else { 0.2 };
        self.build(now);
        self.fill(out);
    }

    /// 摆好网格：每个顶点在画面上哪、朝哪、什么颜色
    fn build(&mut self, now: f32) {
        let x = ((now - self.turned) / TURN).clamp(0.0, 1.0);
        let ease = x * x * (3.0 - 2.0 * x);
        // 稍微过头一点再弹回来
        let over = ease + 0.35 * ease * (1.0 - x);
        let b = blend(pose(self.from, now, self.loud), pose(self.to, now, self.loud), over);
        let (spin, mut flip) = self.turning(now);
        if speed(self.to)[1] == 0.0 {
            flip = mix(flip, 0.0, ease);
        }
        // 正着的时候慢，侧过来只剩一条的时候快
        flip -= 0.38 * (2.0 * flip).sin();
        let swing = if self.from == self.to { 0.0 } else { 0.55 * (PI * ease).sin() };
        let yaw = -0.24 + mix(0.26 * (now * 1.5).sin(), 0.36 + 0.95 * (now * 0.8).sin(), b.sway) + flip + swing;
        let pitch = 0.40 + mix(0.10 * (now * 1.1).cos(), 0.45 * (now * 0.55).cos(), b.sway);
        let is = |shape: Shape| mix((self.from == shape) as u8 as f32, (self.to == shape) as u8 as f32, ease);
        let (wait, bad) = (is(Shape::Wait), is(Shape::Fail));

        let seen = |p: Three| {
            let [x, z] = turn([p[0], p[2]], -yaw);
            let [y, z] = turn([p[1], z], pitch);
            [x, y, z]
        };
        let scale = SIDE * self.width as f32 / 2.16;
        let middle = [self.width as f32 * 0.5, self.tall() as f32 * 0.5];
        let tube: Vec<(f32, f32)> = (0..TUBE).map(|j| (j as f32 / TUBE as f32 * TAU).sin_cos()).collect();
        let mut shell: Vec<(Three, Three, f32)> = Vec::with_capacity(AROUND * TUBE);
        for i in 0..AROUND {
            let a = i as f32 / AROUND as f32 * TAU;
            let twice = (2.0 * a).sin();
            let round = radius(&b, a, a + spin, now);
            for &(s, c) in &tube {
                let (mut r, mut on, mut q) = (round, a + spin, [0.0; 3]);
                // 两瓣的那种粗细看的是不跟着转的角度，它又看前后在哪：来回算两遍就准了
                for _ in 0..if b.two == 0.0 { 1 } else { 3 } {
                    let far = b.ring + r * (1.0 + c);
                    let z = r * s / flat(&b, r) + b.saddle * twice * far + b.cup * (far - 0.55);
                    // 瓣从前到后拧过去一点
                    on = a + spin - 0.45 * z;
                    q = [far * on.cos(), far * on.sin(), z];
                    if b.two != 0.0 {
                        r = radius(&b, a, on, now);
                    }
                }
                shell.push((placed(&b, q), q, on));
            }
        }
        self.mesh.clear();
        for i in 0..AROUND {
            for j in 0..TUBE {
                let get = |i: usize, j: usize| shell[i % AROUND * TUBE + j % TUBE].0;
                let (p, _, on) = shell[i * TUBE + j];
                let along = add(get(i + 1, j), get(i + AROUND - 1, j), -1.0);
                let about = add(get(i, j + 1), get(i, j + TUBE - 1), -1.0);
                let g = unit(cross(along, about));
                let near = |step: f32| away(&b, local(&b, add(p, g, step)), spin, now);
                let hollow = (0.35 + 0.65 * (near(0.10) + near(0.22)) / 0.19).clamp(0.0, 1.0);
                let own = hue(&self.colors, ((on - spin * 0.5) / TAU).rem_euclid(1.0));
                let high = (0.5 + 0.6 * p[1]).clamp(0.0, 1.0);
                let own = blend3(own, blend3(self.warm[0], self.warm[1], high), 0.94 * wait);
                let color = blend3(own, blend3(self.red[0], self.red[1], high), 0.94 * bad);
                let v = seen(p);
                // 近的大一点、远的小一点
                let big = scale / (1.0 - v[2] * 0.2 / 1.5);
                let at = [middle[0] + v[0] * big, middle[1] - v[1] * big, v[2]];
                self.mesh.push(Point { at, normal: seen(g), color, hollow });
            }
        }
    }

    /// 横着切成几条，各画各的，写成 I420
    fn fill(&mut self, out: &mut Vec<u8>) {
        let (width, tall, size) = (self.width, self.tall(), self.width * self.height);
        out.clear();
        out.resize(size, GROUND.0);
        out.resize(size * 3 / 2, GROUND.1);
        self.depth.resize(width * tall * 4, f32::MIN);
        self.light.resize(width * tall * 4, [0; 3]);
        let above = (self.height - tall) / 4 * 2;
        let rows = tall.div_ceil(self.threads * 2) * 2;
        let (luma, chroma) = out.split_at_mut(size);
        let (blue, red) = chroma.split_at_mut(size / 4);
        let (mesh, lamps, gamma) = (&self.mesh[..], &self.lamps, &self.gamma[..]);
        let bands = (self.depth.chunks_mut(rows * width * 4).zip(self.light.chunks_mut(rows * width * 4)))
            .zip(luma[above * width..][..tall * width].chunks_mut(rows * width))
            .zip(blue[above / 2 * (width / 2)..].chunks_mut(rows / 2 * (width / 2)))
            .zip(red[above / 2 * (width / 2)..].chunks_mut(rows / 2 * (width / 2)))
            .enumerate();
        std::thread::scope(|scope| {
            for (index, ((((depth, light), luma), blue), red)) in bands {
                let mut band = Band { top: index * rows, width, lamps, gamma, depth, light };
                let mut paint = move || {
                    band.fill(mesh);
                    band.write(luma, blue, red);
                };
                if self.threads == 1 {
                    paint();
                } else {
                    scope.spawn(paint);
                }
            }
        });
    }
}

/// 画面里横着的一条
struct Band<'a> {
    top: usize,
    width: usize,
    lamps: &'a Lamps,
    gamma: &'a [u8],
    depth: &'a mut [f32],
    light: &'a mut [[u8; 3]],
}

impl Band<'_> {
    fn fill(&mut self, mesh: &[Point]) {
        // 没画到的看深浅就知道，颜色不用抹
        self.depth.fill(f32::MIN);
        for i in 0..AROUND {
            for j in 0..TUBE {
                let at = |i: usize, j: usize| &mesh[i % AROUND * TUBE + j % TUBE];
                let [a, b, c, d] = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
                self.triangle(a, b, c);
                self.triangle(a, c, d);
            }
        }
    }

    fn triangle(&mut self, a: &Point, b: &Point, c: &Point) {
        let area = (b.at[0] - a.at[0]) * (c.at[1] - a.at[1]) - (b.at[1] - a.at[1]) * (c.at[0] - a.at[0]);
        // 背过去的不画（画面上竖着的朝下，正面的是负的）
        if area > -1e-6 {
            return;
        }
        let least = |n: usize| a.at[n].min(b.at[n]).min(c.at[n]).max(0.0) as usize;
        let most = |n: usize| a.at[n].max(b.at[n]).max(c.at[n]).max(0.0) as usize + 1;
        let bottom = self.top + self.depth.len() / (self.width * 4);
        let three = |a: Three, b: Three, c: Three, [u, v, w]: Three| [0, 1, 2].map(|n| u * a[n] + v * b[n] + w * c[n]);
        // 三条边各在哪一侧：横着、竖着走一格各变多少
        let edge = |p: Three, q: Three| {
            let (across, down) = ((p[1] - q[1]) / area, (q[0] - p[0]) / area);
            [across, down, -p[0] * across - p[1] * down]
        };
        let edges = [edge(b.at, c.at), edge(c.at, a.at), edge(a.at, b.at)];
        for row in least(1).max(self.top)..most(1).min(bottom) {
            for column in least(0)..most(0).min(self.width) {
                // 一个像素里的几个点各比各的远近，光只照一次
                let mut light = None;
                for (n, (x, y)) in SPOTS.iter().enumerate() {
                    let (px, py) = (column as f32 + x, row as f32 + y);
                    let at = edges.map(|[across, down, start]| across * px + down * py + start);
                    if at.iter().any(|part| *part < 0.0) {
                        continue;
                    }
                    let depth = at[0] * a.at[2] + at[1] * b.at[2] + at[2] * c.at[2];
                    let index = ((row - self.top) * self.width + column) * 4 + n;
                    if depth <= self.depth[index] {
                        continue;
                    }
                    self.depth[index] = depth;
                    self.light[index] = *light.get_or_insert_with(|| {
                        let hollow = at[0] * a.hollow + at[1] * b.hollow + at[2] * c.hollow;
                        let normal = unit(three(a.normal, b.normal, c.normal, at));
                        let light = self.lamps.shade(normal, three(a.color, b.color, c.color, at), hollow);
                        light.map(|light| self.gamma[(light.clamp(0.0, 1.0) * 1024.0) as usize])
                    });
                }
            }
        }
    }

    /// 四个点并成一个像素：按屏幕上的亮度平均，边上才是匀着暗下去的
    fn write(&self, luma: &mut [u8], blue: &mut [u8], red: &mut [u8]) {
        let width = self.width;
        for y in (0..luma.len() / width).step_by(2) {
            for x in (0..width).step_by(2) {
                let places = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)].map(|(x, y)| y * width + x);
                if places.iter().all(|place| self.depth[place * 4..place * 4 + 4].iter().all(|depth| *depth == f32::MIN)) {
                    continue;
                }
                let mut four = [0.0; 3];
                for place in places {
                    let mut sum = [0u32; 3];
                    for index in (place * 4..place * 4 + 4).filter(|index| self.depth[*index] != f32::MIN) {
                        for (sum, light) in sum.iter_mut().zip(self.light[index]) {
                            *sum += light as u32;
                        }
                    }
                    let color = sum.map(|sum| sum as f32 / (4.0 * 255.0));
                    luma[place] = coded(color).0;
                    four = add(four, color, 0.25);
                }
                let index = y / 2 * (width / 2) + x / 2;
                (_, blue[index], red[index]) = coded(four);
            }
        }
    }
}

/// 视频里的颜色（BT.601）：亮度、偏蓝、偏红
fn coded([r, g, b]: Three) -> (u8, u8, u8) {
    let light = 16.5 + 65.481 * r + 128.553 * g + 24.966 * b;
    (light as u8, (128.5 - 37.797 * r - 74.203 * g + 112.0 * b) as u8, (128.5 + 112.0 * r - 93.786 * g - 18.214 * b) as u8)
}

impl Lamps {
    /// 照在釉面上的样子
    fn shine(&self, d: Three) -> f32 {
        const SOFT: f32 = 0.06;
        let f = dot(d, self.window);
        let mut light = 0.0;
        if f > 0.01 {
            let [x, y] = [(self.across, 0.62), (self.up, 0.26)].map(|(axis, half)| (dot(d, axis) / f).abs() - half);
            light = (1.0 - smooth(-SOFT, SOFT, x)) * (1.0 - smooth(-SOFT, SOFT, y));
        }
        light + 0.45 * smooth(0.836, 0.93, dot(d, self.strip))
    }

    fn shade(&self, s: Three, c: Three, hollow: f32) -> Three {
        let front = s[2].clamp(0.0, 1.0);
        let facing = dot(s, self.window);
        let day = (0.42 + 0.58 * facing).clamp(0.0, 1.0);
        // 光从左上进去，从右下透出来：像彩色玻璃，背光那边反而更鲜
        let through = (0.5 - 0.5 * facing).clamp(0.0, 1.0).powi(2) * (0.35 + 0.65 * front);
        let rim = (1.0 - front).powi(4);
        // 迎面看过去、照出来的是哪边
        let bounce = [2.0 * s[2] * s[0], 2.0 * s[2] * s[1], 2.0 * s[2] * s[2] - 1.0];
        let shine = self.shine(bounce) * (0.55 + 0.45 * rim) * mix(0.5, 1.0, hollow);
        let body = (0.42 + 0.84 * day * day) * hollow + 0.55 * through;
        c.map(|c| (mix(c * body, c * 1.25 + 0.05, rim * 0.6) + (0.80 + c * 0.15) * shine).min(1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Shape; 18] = [
        Shape::Think,
        Shape::Read,
        Shape::Write,
        Shape::Run,
        Shape::Search,
        Shape::Web,
        Shape::Say,
        Shape::Team,
        Shape::Wait,
        Shape::Hear,
        Shape::Fail,
        Shape::Image,
        Shape::Tool,
        Shape::Memory,
        Shape::Folder,
        Shape::Clock,
        Shape::Key,
        Shape::Home,
    ];

    /// 画面里环占了哪些点、平均偏蓝偏红多少
    fn look(picture: &[u8]) -> (Vec<bool>, [f32; 2]) {
        assert_eq!(picture.len(), WIDTH * HEIGHT * 3 / 2);
        let ring: Vec<bool> = picture[..WIDTH * HEIGHT].iter().map(|light| *light > 50).collect();
        let at = |plane: usize, x: usize, y: usize| picture[WIDTH * HEIGHT + plane * WIDTH * HEIGHT / 4 + y * WIDTH / 2 + x] as f32;
        let on: Vec<(usize, usize)> =
            (0..HEIGHT / 2).flat_map(|y| (0..WIDTH / 2).map(move |x| (x, y))).filter(|(x, y)| ring[y * 2 * WIDTH + x * 2]).collect();
        (ring, [0, 1].map(|plane| on.iter().map(|(x, y)| at(plane, *x, *y)).sum::<f32>() / on.len().max(1) as f32))
    }

    const WIDTH: usize = 240;
    const HEIGHT: usize = 428;

    /// 测试没优化过，画得慢：小一点
    fn small() -> Face {
        Face::new(WIDTH, HEIGHT, 2)
    }

    fn area(ring: &[bool]) -> usize {
        ring.iter().filter(|on| **on).count()
    }

    /// 每个姿势停下来、变到下一个的中间都有东西，不顶到边上；底是干净的
    #[test]
    fn every_shape_shows_and_never_vanishes_midway() {
        let (mut face, mut picture, mut now) = (small(), Vec::new(), 0.0);
        for shape in ALL {
            for frame in 0..6 {
                now += 0.13;
                face.draw(shape, now, if frame % 3 != 1 { 1.0 } else { 0.2 }, &mut picture);
                let (ring, _) = look(&picture);
                assert!(area(&ring) > 1800, "{shape:?} 第 {frame} 帧只有 {} 个点", area(&ring));
                // 长屏手机铺满时左右各裁掉一成
                let edge = (0..HEIGHT).any(|y| (0..WIDTH / 10).any(|x| ring[y * WIDTH + x] || ring[(y + 1) * WIDTH - 1 - x]));
                let above = (HEIGHT - WIDTH * 6 / 5) / 2 + 2;
                let out = ring[..above * WIDTH].iter().chain(&ring[(HEIGHT - above) * WIDTH..]).any(|on| *on);
                assert!(!edge && !out, "{shape:?} 第 {frame} 帧顶到边上了");
                // 底是纯黑的
                assert_eq!([picture[0], picture[WIDTH * HEIGHT], picture[WIDTH * HEIGHT * 5 / 4]], [16, 128, 128]);
            }
            assert_eq!(face.to, shape);
        }
    }

    /// 等你偏黄、没成偏红，别的是那一圈颜色；换的时候是慢慢变过去的
    #[test]
    fn tells_waiting_and_failing_by_color() {
        let (mut face, mut picture) = (small(), Vec::new());
        let mut color = |shape, now| {
            face.draw(shape, now, 0.0, &mut picture);
            look(&picture).1
        };
        let calm = color(Shape::Home, 0.0);
        let (started, half, wait) = (color(Shape::Wait, 1.0), color(Shape::Wait, 1.3), color(Shape::Wait, 1.7));
        assert!(calm[0] > 135.0 && (started[0] - calm[0]).abs() < 12.0, "{calm:?} {started:?}");
        assert!(wait[0] < 90.0 && wait[1] > 150.0 && half[0] > wait[0] + 10.0 && half[0] < calm[0] - 10.0, "{half:?} {wait:?}");
        color(Shape::Fail, 2.0);
        let fail = color(Shape::Fail, 2.7);
        assert!(fail[1] > 170.0 && fail[0] > wait[0], "{fail:?}");
    }

    /// 说话时声音越大环撑得越开；一直在动
    #[test]
    fn grows_with_the_voice_and_keeps_moving() {
        let wide = |loud: f32| {
            let (mut face, mut picture) = (small(), Vec::new());
            for frame in 0..12 {
                face.draw(Shape::Say, 1.0 + frame as f32 * 0.1, loud, &mut picture);
            }
            area(&look(&picture).0)
        };
        let (soft, loud) = (wide(0.0), wide(1.0));
        assert!(loud as f32 > soft as f32 * 1.15, "{soft} {loud}");
        for shape in ALL {
            let (mut face, mut before, mut after) = (small(), Vec::new(), Vec::new());
            face.draw(shape, 1.0, 0.0, &mut before);
            face.draw(shape, 2.0, 0.0, &mut before);
            face.draw(shape, 2.4, 0.0, &mut after);
            let moved = look(&before).0.iter().zip(&look(&after).0).filter(|(a, b)| a != b).count();
            assert!(moved > 200, "{shape:?} 只动了 {moved} 个点");
        }
    }

    /// 变到一半又换了主意：先变完，再从那个样子接着变；换个大小画的样子一样
    #[test]
    fn finishes_one_change_before_the_next() {
        let (mut face, mut picture) = (small(), Vec::new());
        face.draw(Shape::Run, 1.0, 0.0, &mut picture);
        face.draw(Shape::Web, 1.3, 0.0, &mut picture);
        assert_eq!((face.from, face.to), (Shape::Home, Shape::Run));
        face.draw(Shape::Web, 1.7, 0.0, &mut picture);
        assert_eq!((face.from, face.to, face.turned), (Shape::Run, Shape::Web, 1.7));
        let one = look(&picture);
        face.resize(WIDTH * 2, HEIGHT * 2);
        face.draw(Shape::Web, 1.7, 0.0, &mut picture);
        assert_eq!(picture.len(), WIDTH * HEIGHT * 6);
        let big = picture[..WIDTH * HEIGHT * 4].iter().filter(|light| **light > 50).count();
        assert!((big as f32 / 4.0 / area(&one.0) as f32 - 1.0).abs() < 0.05);
    }

    /// 边上一级一级暗下去，不是一格亮一格黑；几条线程画的和一条画的一样，接缝看不出来
    #[test]
    fn edges_are_smooth_and_bands_join() {
        let (mut alone, mut picture, mut other) = (Face::new(WIDTH, HEIGHT, 1), Vec::new(), Vec::new());
        alone.draw(Shape::Wait, 1.0, 0.0, &mut picture);
        alone.draw(Shape::Wait, 2.0, 0.0, &mut picture);
        let (mut edges, mut smooth) = (0, 0);
        for row in picture[..WIDTH * HEIGHT].chunks(WIDTH) {
            for three in row.windows(3).filter(|three| three[0] == 16 && three[1] != 16) {
                edges += 1;
                smooth += ((three[1] as f32) < three[2] as f32 * 0.85) as usize;
            }
        }
        assert!(edges > 150 && smooth * 2 > edges, "{edges} {smooth}");
        for threads in [2, 3, 4] {
            let mut face = Face::new(WIDTH, HEIGHT, threads);
            face.draw(Shape::Wait, 1.0, 0.0, &mut other);
            face.draw(Shape::Wait, 2.0, 0.0, &mut other);
            assert!(picture == other, "{threads} 条线程画的不一样");
        }
    }

    #[test]
    fn every_tool_has_a_shape() {
        for (name, shape) in [
            ("read_file", Shape::Read),
            ("run_shell", Shape::Run),
            ("friday_browser__browser_act", Shape::Web),
            ("friday__search_memory", Shape::Memory),
            ("create_session", Shape::Team),
            ("github__read_file", Shape::Tool),
            ("没见过的", Shape::Tool),
        ] {
            assert_eq!(of_tool(name), shape, "{name}");
        }
    }
}
