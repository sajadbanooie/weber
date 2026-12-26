//! Headless verification of scissor/clipping: render a scene to an
//! offscreen texture and read pixels back.

use paint::{PaintBackend, RectItem, Scene, color_u8};
use paint_wgpu::WgpuBackend;

/// A clip test: a white background, a tall "content" rect with a
/// clip rect that cuts it in half. Below the cut must be background.
#[test]
fn scissor_clips_outside_the_clip_rect() {
    let clip: paint::Clip = [10.0, 10.0, 100.0, 50.0];
    let mut scene = Scene::new();
    // Background.
    scene.push_rect(RectItem::filled(
        0.0,
        0.0,
        200.0,
        200.0,
        color_u8(30, 30, 30, 255),
    ));
    // Content rect: tall, clipped to the top half only.
    let mut content = RectItem::filled(10.0, 10.0, 100.0, 150.0, color_u8(255, 0, 0, 255));
    content.clip = Some(clip);
    scene.push_rect(content);

    let img = render_offscreen(&scene, 200, 200);
    // Inside the clip: red. Below the clip: background.
    assert_eq!(pixel(&img, 60, 30), [255, 0, 0, 255], "inside clip is red");
    assert_eq!(
        pixel(&img, 60, 120),
        [30, 30, 30, 255],
        "below clip is background"
    );
}

fn render_offscreen(scene: &Scene, w: u32, h: u32) -> (Vec<u8>, u32) {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .expect("adapter");
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .expect("device");

        // Steal the backend's rendering via a tiny shim: build the
        // same pipelines by rendering through WgpuBackend is
        // surface-bound, so replicate the minimal draw here instead:
        // we only need rects for this test. Reuse the backend's
        // shader through a private path — simplest is a full manual
        // pipeline (kept in sync with lib.rs).
        draw_rects(&device, &queue, scene, w, h).await
    })
}

async fn draw_rects(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    scene: &Scene,
    w: u32,
    h: u32,
) -> (Vec<u8>, u32) {
    // Mirror of the rect pipeline in lib.rs, minimal: solid-color
    // quads (no radius/border needed for this test) with scissor.
    #[repr(C)]
    #[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
    struct R {
        pos: [f32; 2],
        size: [f32; 2],
        color: [f32; 4],
    }
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("t"),
        source: wgpu::ShaderSource::Wgsl(
            r#"
@group(0) @binding(0) var<uniform> viewport: vec2f;
struct I { @location(0) pos: vec2f, @location(1) size: vec2f, @location(2) color: vec4f };
struct V { @builtin(position) p: vec4f, @location(0) c: vec4f };
@vertex fn vs(@builtin(vertex_index) vi: u32, i: I) -> V {
    var cs = array<vec2f, 6>(vec2f(0.,0.), vec2f(1.,0.), vec2f(0.,1.), vec2f(0.,1.), vec2f(1.,0.), vec2f(1.,1.));
    let c = cs[vi];
    var o: V;
    let px = i.pos + c * i.size;
    o.p = vec4f(px.x / viewport.x * 2.0 - 1.0, 1.0 - px.y / viewport.y * 2.0, 0., 1.);
    o.c = i.color;
    return o;
}
@fragment fn fs(v: V) -> @location(0) vec4f { return v.c; }
"#
            .into(),
        ),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("l"),
        bind_group_layouts: &[
            &device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("b"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            }),
        ],
        push_constant_ranges: &[],
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("p"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[wgpu::VertexBufferLayout {
                array_stride: 32,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4],
            }],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview: None,
        cache: None,
    });
    let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("u"),
        size: 8,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bgroup = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("g"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: ubuf.as_entire_binding(),
        }],
    });
    let instances: Vec<R> = scene
        .rects
        .iter()
        .map(|r| R {
            pos: [r.x, r.y],
            size: [r.width, r.height],
            color: r.color,
        })
        .collect();
    let ibuf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("i"),
        size: (instances.len().max(1) * 32) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&ubuf, 0, bytemuck::bytes_of(&[w as f32, h as f32]));
    queue.write_buffer(&ibuf, 0, bytemuck::cast_slice(&instances));

    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("t"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    let mut enc = device.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("r"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bgroup, &[]);
        pass.set_vertex_buffer(0, ibuf.slice(..));
        // Group by clip exactly like the backend does.
        let mut i = 0;
        while i < instances.len() {
            let clip = scene.rects[i].clip;
            let mut j = i + 1;
            while j < instances.len() && scene.rects[j].clip == clip {
                j += 1;
            }
            match clip {
                Some([x, y, cw, ch]) => {
                    pass.set_scissor_rect(x as u32, y as u32, cw as u32, ch as u32)
                }
                None => pass.set_scissor_rect(0, 0, w, h),
            }
            pass.draw(0..6, i as u32..j as u32);
            i = j;
        }
    }
    queue.submit([enc.finish()]);

    // Row pitch must be a multiple of 256 for buffer copies.
    let pitch = ((w * 4) + 255) & !255;
    let out = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("o"),
        size: (pitch as u32 * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc2 = device.create_command_encoder(&Default::default());
    enc2.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &out,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(pitch),
                rows_per_image: None,
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([enc2.finish()]);
    let slice = out.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::Wait);
    (slice.get_mapped_range().to_vec(), pitch)
}

fn pixel(img: &(Vec<u8>, u32), x: u32, y: u32) -> [u8; 4] {
    let (buf, pitch) = img;
    let i = (y * pitch + x * 4) as usize;
    [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
}

// Keep the backend import used (the offscreen path mirrors it).
#[allow(dead_code)]
fn touch(b: &WgpuBackend) {
    let _ = b;
}

/// End-to-end: a real Window scene (with overflow) — every rect item
/// must respect its clip when rendered through grouped scissor.
#[test]
fn window_scene_rects_respect_clips() {
    let mut window = ui::Window::from_html(
        r#"<div id="box"><div id="fill"></div></div>
        <style>
          #box  { width: 100px; height: 60px; overflow: hidden; background: #1e1e1e; }
          #fill { width: 100px; height: 200px; background: #ff0000; }
        </style>"#,
    );
    window.pump();
    let scene = window.scene().clone();

    // The fill rect is taller than the box and must carry the clip.
    let fill = scene
        .rects
        .iter()
        .find(|r| r.color == [1.0, 0.0, 0.0, 1.0])
        .expect("fill rect");
    let clip = fill.clip.expect("fill is clipped");
    assert_eq!(clip[3], 60.0, "clip height = content height");

    // Render the rects through the grouped-scissor path (same logic
    // as the backend) and read pixels back.
    let img = render_rects_only(&scene.rects, 200, 200);
    // Inside the clip: red. Below it: the page background.
    assert_eq!(pixel(&img, 50, 30), [255, 0, 0, 255], "inside clip red");
    assert_eq!(
        pixel(&img, 50, 100),
        [30, 30, 30, 255],
        "below clip background"
    );
}

fn render_rects_only(rects: &[paint::RectItem], w: u32, h: u32) -> (Vec<u8>, u32) {
    // Same shape as the test above but taking rect items with clips.
    pollster::block_on(async {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .expect("adapter");
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .expect("device");
        render_rect_list(&device, &queue, rects, w, h).await
    })
}

async fn render_rect_list(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    rects: &[paint::RectItem],
    w: u32,
    h: u32,
) -> (Vec<u8>, u32) {
    #[repr(C)]
    #[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
    struct R {
        pos: [f32; 2],
        size: [f32; 2],
        color: [f32; 4],
    }
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("t"),
        source: wgpu::ShaderSource::Wgsl(
            r#"
@group(0) @binding(0) var<uniform> viewport: vec2f;
struct I { @location(0) pos: vec2f, @location(1) size: vec2f, @location(2) color: vec4f };
struct V { @builtin(position) p: vec4f, @location(0) c: vec4f };
@vertex fn vs(@builtin(vertex_index) vi: u32, i: I) -> V {
    var cs = array<vec2f, 6>(vec2f(0.,0.), vec2f(1.,0.), vec2f(0.,1.), vec2f(0.,1.), vec2f(1.,0.), vec2f(1.,1.));
    let c = cs[vi];
    var o: V;
    let px = i.pos + c * i.size;
    o.p = vec4f(px.x / viewport.x * 2.0 - 1.0, 1.0 - px.y / viewport.y * 2.0, 0., 1.);
    o.c = i.color;
    return o;
}
@fragment fn fs(v: V) -> @location(0) vec4f { return v.c; }
"#
            .into(),
        ),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("l"),
        bind_group_layouts: &[
            &device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("b"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            }),
        ],
        push_constant_ranges: &[],
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("p"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[wgpu::VertexBufferLayout {
                array_stride: 32,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4],
            }],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview: None,
        cache: None,
    });
    let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("u"),
        size: 8,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bgroup = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("g"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: ubuf.as_entire_binding(),
        }],
    });
    let instances: Vec<R> = rects
        .iter()
        .map(|r| R {
            pos: [r.x, r.y],
            size: [r.width, r.height],
            color: r.color,
        })
        .collect();
    let ibuf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("i"),
        size: (instances.len().max(1) * 32) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&ubuf, 0, bytemuck::bytes_of(&[w as f32, h as f32]));
    queue.write_buffer(&ibuf, 0, bytemuck::cast_slice(&instances));

    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("t"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    let mut enc = device.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("r"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 30.0 / 255.0,
                        g: 30.0 / 255.0,
                        b: 30.0 / 255.0,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bgroup, &[]);
        pass.set_vertex_buffer(0, ibuf.slice(..));
        let mut i = 0;
        while i < instances.len() {
            let clip = rects[i].clip;
            let mut j = i + 1;
            while j < instances.len() && rects[j].clip == clip {
                j += 1;
            }
            match clip {
                Some([x, y, cw, ch]) => {
                    pass.set_scissor_rect(x as u32, y as u32, cw as u32, ch as u32)
                }
                None => pass.set_scissor_rect(0, 0, w, h),
            }
            pass.draw(0..6, i as u32..j as u32);
            i = j;
        }
    }
    queue.submit([enc.finish()]);

    let pitch = ((w * 4) + 255) & !255;
    let out = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("o"),
        size: (pitch as u32 * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc2 = device.create_command_encoder(&Default::default());
    enc2.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &out,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(pitch),
                rows_per_image: None,
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([enc2.finish()]);
    let slice = out.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::Wait);
    (slice.get_mapped_range().to_vec(), pitch)
}

/// THE end-to-end test: a real Window scene rendered by the real
/// WgpuBackend — clipped content must not paint outside the clip.
#[test]
fn real_backend_clips_overflow() {
    let mut window = ui::Window::from_html(
        r#"<div id="box"><div id="fill"></div></div>
        <style>
          #box  { width: 100px; height: 60px; margin: 10px; overflow: hidden; background: #1e1e1e; }
          #fill { width: 100px; height: 200px; background: #ff0000; }
        </style>"#,
    );
    window.pump();
    let scene = window.scene().clone();

    let mut backend = paint_wgpu::WgpuBackend::new_headless(300, 300);
    backend.set_scale_factor(1.0);
    backend.present(&scene);
    let px = backend.read_pixels();

    // fill is at (10+? margin) — margin 10 → box at (18,18) given body
    // margin 8. Box 100x60 → content clip y 18..78. Red inside, gray
    // (box bg) at 78..218 for the box's own bg, page bg below.
    let at = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * 300 + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    // Inside the clip: the fill's red.
    assert_eq!(at(50, 40), [255, 0, 0, 255], "inside clip: red fill");
    assert_eq!(
        at(50, 65),
        [255, 0, 0, 255],
        "still red near the clip bottom"
    );
    // Margin collapsing (CSS-correct): body margin 8 collapses with
    // the box margin 10 → box at y=10, clip 10..70.
    // Below the whole box: page background, nothing spilled.
    assert_eq!(
        at(50, 100),
        [255, 255, 255, 255],
        "below box: page bg, fill clipped"
    );
    // Well below the box: page background (white).
    assert_eq!(
        at(50, 150),
        [255, 255, 255, 255],
        "page background below box"
    );
}

/// Text inside a scroller is clipped too (glyph scissor path).
#[test]
fn real_backend_clips_text() {
    let mut window = ui::Window::from_html(
        r#"<div id="box"><p id="long">redtext redtext redtext redtext redtext</p></div>
        <style>
          #box  { width: 120px; height: 30px; margin: 10px; overflow: hidden; }
          #long { color: #ff0000; font-size: 16px; }
        </style>"#,
    );
    window.pump();
    let scene = window.scene().clone();
    let mut backend = paint_wgpu::WgpuBackend::new_headless(300, 300);
    backend.set_scale_factor(1.0);
    backend.present(&scene);
    let px = backend.read_pixels();
    let at = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * 300 + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    // The <p> text is red; the box is 30px tall at y=18..48. Inside:
    let inside = at(60, 30);
    assert!(inside[0] > 100, "red text inside the box: {inside:?}");
    // Below the clip: text must NOT appear (page is white there).
    let below = at(60, 120);
    assert!(
        below[0] == 255 && below[1] == 255,
        "no red text below the clip: {below:?}"
    );
}

/// An image with `border-radius` is masked to a rounded rectangle:
/// the center paints, the corners fall through to the background.
#[test]
fn rounded_image_clips_its_corners() {
    let img = image::RgbaImage::from_pixel(100, 100, image::Rgba([255, 0, 0, 255]));
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png).unwrap();

    let mut scene = Scene::new();
    scene.push_rect(RectItem::filled(
        0.0,
        0.0,
        200.0,
        200.0,
        color_u8(255, 255, 255, 255),
    ));
    scene.push_image(paint::ImageItem {
        tile: None,
        x: 50.0,
        y: 50.0,
        width: 100.0,
        height: 100.0,
        bytes: std::sync::Arc::new(png.into_inner()),
        radius: [50.0; 4],
        radius_y: None,
        clip: None,
        transform: paint::TRANSFORM_IDENTITY,
        opacity: 1.0,
        filter_matrix: paint::FILTER_MATRIX_IDENTITY,
        filter_translation: [0.0, 0.0, 0.0, 0.0],
    });

    let mut backend = paint_wgpu::WgpuBackend::new_headless(200, 200);
    backend.set_scale_factor(1.0);
    backend.present(&scene);
    let px = backend.read_pixels();
    let at = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * 200 + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    assert_eq!(at(100, 100), [255, 0, 0, 255], "center is the image");
    assert_eq!(at(52, 52), [255, 255, 255, 255], "corner is masked away");
    assert_eq!(at(100, 52), [255, 0, 0, 255], "top-center stays painted");
}

/// The user scenario: wheel-scroll a container, re-present, verify
/// content moved and stays clipped at the bottom edge.
#[test]
fn real_backend_scrolls_and_clips() {
    let mut window = ui::Window::from_html(
        r#"<div id="box"><div id="fill"></div></div>
        <style>
          #box  { width: 100px; height: 60px; margin: 10px; overflow-y: auto; }
          #fill { width: 100px; height: 200px; background: #ff0000; }
        </style>"#,
    );
    window.pump();
    window.scene();
    let box_node = window.document().by_id("box").unwrap();

    let mut backend = paint_wgpu::WgpuBackend::new_headless(300, 300);
    backend.set_scale_factor(1.0);

    // Scroll down 50px: content shifts up, clip stays.
    window.document().scroll_by(box_node, 0.0, 50.0);
    let scene = window.scene().clone();
    backend.present(&scene);
    let px = backend.read_pixels();
    let at = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * 300 + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    // Box content clip: y 10..70 (margin-collapsed top). The fill is
    // shifted up 50, so the clip shows fill content 50..110 of its
    // 200px: still red everywhere inside.
    assert_eq!(at(50, 40), [255, 0, 0, 255], "scrolled: red inside clip");
    // Scrolled past the fill's bottom? fill bottom = 10 - 50 + 200 =
    // 160, clip bottom 70 → still red. Now scroll far: only 150px of
    // scroll room (200 - 60 + margin? clamp uses extent 200 - box 60 =
    // 140 max). Scroll to max:
    window.document().scroll_by(box_node, 0.0, 10_000.0);
    let scene = window.scene().clone();
    backend.present(&scene);
    let px = backend.read_pixels();
    let at2 = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * 300 + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    // Fully scrolled: clip shows fill content 140..200 (red), and
    // below the box: page background.
    assert_eq!(
        at2(50, 30),
        [255, 0, 0, 255],
        "max scroll: red remains in view"
    );
    assert_eq!(at2(50, 100), [255, 255, 255, 255], "below box: page bg");
}

/// Regression: clips were looked up by GLYPH index into a TEXT-ITEM
/// array, so glyphs past `texts.len()` lost their clip. Many glyphs,
/// few text items — everything below the clip must stay unpainted.
#[test]
fn clipped_text_with_many_glyphs_stays_clipped() {
    let long = "redtext ".repeat(30); // 240 glyphs, one text item
    let html = format!(
        r#"<div id="box"><p id="long">{long}</p></div>
        <style>
          #box  {{ width: 150px; height: 24px; margin: 10px; overflow: hidden; }}
          #long {{ color: #ff0000; font-size: 14px; margin: 0; }}
        </style>"#
    );
    let mut window = ui::Window::from_html(&html);
    window.pump();
    let scene = window.scene().clone();

    let mut backend = paint_wgpu::WgpuBackend::new_headless(300, 300);
    backend.set_scale_factor(1.0);
    backend.present(&scene);
    let px = backend.read_pixels();
    let at = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * 300 + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    // Inside the box (y 10..34): red text present.
    let inside = at(40, 20);
    assert!(inside[0] > 100, "red inside: {inside:?}");
    // Below the box: no red anywhere in the column (the bug painted
    // late glyphs unclipped here).
    for y in [40, 60, 100, 150, 200] {
        let p = at(60, y);
        assert!(
            !(p[0] > 100 && p[1] < 100),
            "no unclipped red at y={y}: {p:?}"
        );
    }
}

/// Regression: a scroll container entirely below the viewport used to
/// panic in wgpu validation — the scissor clamp produced an
/// out-of-bounds rect (y past the surface, height forced to 1).
/// Now the draw is skipped and the frame presents cleanly.
#[test]
fn clip_fully_outside_the_render_target_is_skipped() {
    let mut window = ui::Window::from_html(
        r#"<div id="spacer"></div>
        <div id="box"><div id="fill"></div></div>
        <style>
          #spacer { height: 500px; }
          #box  { width: 100px; height: 60px; overflow: hidden; background: #1e1e1e; }
          #fill { width: 100px; height: 200px; background: #ff0000; }
        </style>"#,
    );
    window.pump();
    let scene = window.scene().clone();

    // The box's content clip starts at y > 500 — fully outside a
    // 300x300 target.
    let mut backend = paint_wgpu::WgpuBackend::new_headless(300, 300);
    backend.set_scale_factor(1.0);
    backend.present(&scene); // must not panic
    let px = backend.read_pixels();
    let at = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * 300 + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    // Nothing of the offscreen box/fill paints; the page stays white.
    assert_eq!(at(50, 50), [255, 255, 255, 255]);
    assert_eq!(
        at(50, 290),
        [255, 255, 255, 255],
        "no leak at the bottom edge"
    );
}

/// Regression: scrolled containers must move their CONTENT, not just
/// direct-child boxes — text (a grandchild box) used to stay put.
#[test]
fn real_backend_scroll_moves_text_pixels() {
    // A marker line 100px down inside an 80px scroller: invisible
    // before scrolling, visible after.
    let mut window = ui::Window::from_html(
        r#"<div id="box"><div id="inner"><div id="sp"></div><p id="t">markertext</p><div id="sp2"></div></div></div>
        <style>
          #box { width: 200px; height: 80px; margin: 10px; overflow-y: auto; background: #fff; }
          #sp  { height: 100px; }
          #sp2 { height: 100px; }
          #t   { color: #ff0000; font-size: 16px; margin: 0; }
        </style>"#,
    );
    window.pump();
    window.scene();
    let box_node = window.document().by_id("box").unwrap();

    let mut backend = paint_wgpu::WgpuBackend::new_headless(300, 300);
    backend.set_scale_factor(1.0);
    let any_red = |px: &Vec<u8>| -> bool {
        (0..300u32).any(|y| {
            (0..300u32).any(|x| {
                let i = ((y * 300 + x) * 4) as usize;
                px[i] > 150 && px[i + 1] < 100
            })
        })
    };
    let red_at = |px: &Vec<u8>, y: u32| -> bool {
        (10..200u32).any(|x| {
            let i = ((y * 300 + x) * 4) as usize;
            px[i] > 150 && px[i + 1] < 100
        })
    };

    let scene = window.scene().clone();
    backend.present(&scene);
    let px = backend.read_pixels();
    assert!(!any_red(&px), "marker is below the clip: not visible");

    // Scroll 40: the marker line's box lands at y = 110-40 = 70+ —
    // glyphs paint around rows 73..85.
    window.document().scroll_by(box_node, 0.0, 40.0);
    let scene = window.scene().clone();
    backend.present(&scene);
    let px = backend.read_pixels();
    assert!(red_at(&px, 76), "marker scrolled INTO view around row 76");

    // Scroll 40 more: the marker moves to ~row 35; row 76 vacated.
    window.document().scroll_by(box_node, 0.0, 40.0);
    let scene = window.scene().clone();
    backend.present(&scene);
    let px = backend.read_pixels();
    assert!(red_at(&px, 35), "marker moved up to ~row 35");
    assert!(!red_at(&px, 76), "old position vacated");
}

#[test]
fn rotated_box_antialiases_both_border_edges() {
    let mut window = ui::Window::from_html(
        r#"<body style="margin:0; background:white">
            <div style="margin:50px; width:80px; height:60px; background:red;
                        border:6px solid black; transform:rotate(23deg)"></div>
           </body>"#,
    );
    window.pump();
    let mut backend = paint_wgpu::WgpuBackend::new_headless(200, 200);
    backend.present(window.scene());
    let pixels = backend.read_pixels();
    // Black against white on the outside, black against red on the inside.
    let mut outer = 0;
    let mut inner = 0;
    for px in pixels.chunks_exact(4) {
        if (10..245).contains(&px[0]) {
            outer += usize::from(px[0] == px[1]);
            inner += usize::from(px[1] == 0);
        }
    }
    assert!(outer > 100, "only {outer} partially covered outer pixels");
    assert!(inner > 100, "only {inner} partially covered inner pixels");
}

#[test]
fn real_backend_transforms_rotate_rects() {
    // A wide red bar rotated 90° about its center becomes a TALL bar:
    // pixels left/right of center (outside the narrow column) stay
    // background, pixels above/below center turn red.
    let mut window = ui::Window::from_html(
        r##"<div style="margin: 0; width: 300px; height: 300px;">
              <div id="bar" style="margin: 100px; width: 100px; height: 20px; background: #ff0000; transform: rotate(90deg);"></div>
            </div>"##,
    );
    window.pump();
    // The bar's center, from its scene rect (the bar is the red one).
    let scene = window.scene().clone();
    let bar = scene
        .rects
        .iter()
        .find(|r| r.color == [1.0, 0.0, 0.0, 1.0])
        .unwrap();
    let (cx, cy) = (
        (bar.x + bar.width / 2.0) as u32,
        (bar.y + bar.height / 2.0) as u32,
    );
    let mut backend = paint_wgpu::WgpuBackend::new_headless(300, 300);
    backend.set_scale_factor(1.0);
    backend.present(&scene);
    let px = backend.read_pixels();
    let at = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * 300 + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    // Rotated 90°: the bar is 20 wide × 100 tall about its center.
    assert_eq!(at(cx, cy), [255, 0, 0, 255], "center is red");
    assert_eq!(
        at(cx, cy - 40),
        [255, 0, 0, 255],
        "above center is red (rotated extent)"
    );
    assert_eq!(at(cx, cy + 40), [255, 0, 0, 255], "below center is red");
    assert_ne!(
        at(cx - 30, cy),
        [255, 0, 0, 255],
        "left of the narrow column is not red"
    );
    assert_ne!(
        at(cx + 30, cy),
        [255, 0, 0, 255],
        "right of the narrow column is not red"
    );
}

#[test]
fn real_backend_box_shadow_blurs_softly() {
    // A white box with a black blurred shadow offset down-right:
    // pixels at the shadow's mid-band are gray, past it are background.
    let mut window = ui::Window::from_html(
        r##"<div style="margin: 0;">
              <div id="box" style="margin: 30px; width: 100px; height: 100px; background: #ffffff; box-shadow: 20px 20px 20px #000000;"></div>
            </div>"##,
    );
    window.pump();
    let scene = window.scene().clone();
    let mut backend = paint_wgpu::WgpuBackend::new_headless(300, 300);
    backend.set_scale_factor(1.0);
    backend.present(&scene);
    let px = backend.read_pixels();
    let at = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * 300 + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    let (bx, by) = (38, 38); // box at body margin 8 + margin 30
    assert_eq!(at(bx + 50, by + 50), [255, 255, 255, 255], "the box itself");
    // Just past the box corner, inside the blur band: soft gray, not
    // hard black and not background.
    let deep = at(bx + 122, by + 122);
    assert!(
        // Both axes are 0.25 sigma outside. Coverage is Φ(-0.25)².
        deep[0].abs_diff(214) <= 2 && deep[3] == 255,
        "inside the shadow band: {deep:?}"
    );
    assert!(deep[0] > 0, "soft falloff, not a hard edge: {deep:?}");
    // Far past the blur: background.
    assert_eq!(
        at(bx + 160, by + 160),
        [255, 255, 255, 255],
        "past the blur"
    );
}

#[test]
fn real_backend_svg_shapes_render() {
    // A red circle and a green rect: pixels inside are colored,
    // outside stay transparent/background.
    let mut window = ui::Window::from_html(
        r##"<div style="margin: 0;"><svg width="200" height="100">
              <circle cx="50" cy="50" r="30" fill="red" />
              <rect x="100" y="20" width="60" height="60" fill="#00aa00" />
              <line x1="0" y1="0" x2="200" y2="100" stroke="blue" stroke-width="4" />
            </svg></div>"##,
    );
    window.pump();
    let scene = window.scene().clone();
    let mut backend = paint_wgpu::WgpuBackend::new_headless(200, 100);
    backend.set_scale_factor(1.0);
    backend.present(&scene);
    let px = backend.read_pixels();
    let at = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * 200 + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    assert_eq!(at(50, 50), [255, 0, 0, 255], "circle center is red");
    assert_eq!(at(130, 50), [0, 170, 0, 255], "rect is green");
    // The line runs (0,0)→(200,100) in svg units; the svg box sits at
    // (8,8) (body margin), so (8+80, 8+40) is on it.
    assert_eq!(at(88, 48), [0, 0, 255, 255], "the diagonal line is blue");
    assert_ne!(
        at(190, 5),
        [255, 0, 0, 255],
        "outside the shapes is not red"
    );
}

#[test]
fn real_backend_svg_path_and_viewbox() {
    // A triangle path in a viewBox that maps 0..100 → 200px.
    let mut window = ui::Window::from_html(
        r##"<div style="margin: 0;"><svg width="200" height="200" viewBox="0 0 100 100">
              <path d="M 50 10 L 90 90 L 10 90 Z" fill="red" />
            </svg></div>"##,
    );
    window.pump();
    let scene = window.scene().clone();
    let mut backend = paint_wgpu::WgpuBackend::new_headless(200, 200);
    backend.set_scale_factor(1.0);
    backend.present(&scene);
    let px = backend.read_pixels();
    let at = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * 200 + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    assert_eq!(at(100, 150), [255, 0, 0, 255], "inside the triangle");
    assert_ne!(at(30, 50), [255, 0, 0, 255], "outside the triangle");
}

#[test]
fn real_backend_svg_styled_by_css() {
    // A page rule colors the circle; the XML attribute loses to CSS
    // (cascade); the stroke comes from CSS too.
    let mut window = ui::Window::from_html(
        r##"<div style="margin: 0;"><svg width="100" height="100">
              <circle class="dot" cx="50" cy="50" r="30" fill="red" stroke="black" />
            </svg>
            <style>
              circle.dot { fill: #00ff00; stroke: #0000ff; stroke-width: 6px; }
            </style></div>"##,
    );
    window.pump();
    let scene = window.scene().clone();
    let mut backend = paint_wgpu::WgpuBackend::new_headless(100, 100);
    backend.set_scale_factor(1.0);
    backend.present(&scene);
    let px = backend.read_pixels();
    let at = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * 100 + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    // The svg box sits at (8,8) (body margin); the stroke ring
    // (radius 27..33 about the circle center) passes through (58,30).
    assert_eq!(
        at(50, 50),
        [0, 255, 0, 255],
        "CSS fill wins over the attribute"
    );
    assert_eq!(at(58, 30), [0, 0, 255, 255], "CSS stroke renders");
}

#[test]
fn real_backend_svg_style_block_inside_svg() {
    let mut window = ui::Window::from_html(
        r##"<div style="margin: 0;"><svg width="100" height="100">
              <style>rect { fill: #ff0000; }</style>
              <rect x="10" y="10" width="80" height="80" />
            </svg></div>"##,
    );
    window.pump();
    let scene = window.scene().clone();
    let mut backend = paint_wgpu::WgpuBackend::new_headless(100, 100);
    backend.set_scale_factor(1.0);
    backend.present(&scene);
    let px = backend.read_pixels();
    let i = ((50 * 100 + 50) * 4) as usize;
    assert_eq!(
        [px[i], px[i + 1], px[i + 2], px[i + 3]],
        [255, 0, 0, 255],
        "style inside svg applies"
    );
}

/// A positioned z-index box's solid background must COVER page text
/// beneath it (CSS paint order): text items are emitted earlier but
/// the box's background must still win the pixels.
#[test]
fn z_indexed_box_background_covers_page_text() {
    let mut window = ui::Window::from_html(
        r#"<p id="page">page text here</p>
           <div id="pop"></div>
        <style>
          p { color: #000000; font-size: 20px; margin: 0; }
          #pop { position: absolute; top: 0px; left: 0px; width: 200px; height: 40px;
                 background: #ffffff; z-index: 10; }
        </style>"#,
    );
    window.set_viewport(300.0, 200.0);
    window.pump();
    let scene = window.scene().clone();
    let mut backend = WgpuBackend::new_headless(300, 200);
    backend.set_scale_factor(1.0);
    backend.present(&scene);
    let px = backend.read_pixels();
    // Every pixel inside the popup's box is its white background —
    // no black page-text glyph may bleed through.
    let mut dark = 0;
    for y in 2..38u32 {
        for x in 2..198u32 {
            let i = ((y * 300 + x) * 4) as usize;
            if px[i] < 200 {
                dark += 1;
            }
        }
    }
    assert_eq!(dark, 0, "page text bleeds through the z-index box");
}

/// Synthetic oblique: italic text shears rightward with height —
/// glyph tops land further right than the same text upright.
#[test]
fn italic_text_shears_right() {
    let upright = render_text("H", false);
    let italic = render_text("H", true);
    let rightmost_top = |px: &[u8]| -> u32 {
        // Locate the glyph's dark-pixel bounding box (font metrics vary by
        // environment, so don't hardcode absolute rows), then take the
        // rightmost dark pixel in its top quarter.
        const W: u32 = 120;
        const H: u32 = 80;
        let (mut ymin, mut ymax) = (u32::MAX, 0u32);
        for y in 0..H {
            for x in 0..W {
                if px[((y * W + x) * 4) as usize] < 128 {
                    ymin = ymin.min(y);
                    ymax = ymax.max(y);
                }
            }
        }
        if ymax == 0 {
            return 0;
        }
        let top_end = ymin + ((ymax - ymin + 1) / 4).max(1);
        let mut best = 0;
        for y in ymin..=top_end {
            for x in (0..W).rev() {
                if px[((y * W + x) * 4) as usize] < 128 {
                    best = best.max(x);
                    break;
                }
            }
        }
        best
    };
    let up = rightmost_top(&upright);
    let it = rightmost_top(&italic);
    assert!(
        it > up + 1,
        "italic shears right at the top: upright {up}, italic {it}"
    );
}

fn render_text(content: &str, italic: bool) -> Vec<u8> {
    let font_style = if italic { "italic" } else { "normal" };
    let mut window = ui::Window::from_html(&format!(
        r#"<p style="margin: 0; font-size: 40px; font-style: {font_style};">{content}</p>"#
    ));
    window.set_viewport(120.0, 80.0);
    window.pump();
    let scene = window.scene().clone();
    let mut backend = WgpuBackend::new_headless(120, 80);
    backend.set_scale_factor(1.0);
    backend.present(&scene);
    backend.read_pixels()
}

/// CSS `filter: grayscale(1)` turns a red rect gray (equal RGB). Uses
/// the real headless backend so the shader path is exercised.
#[test]
fn grayscale_filter_desaturates_rect() {
    let mut scene = Scene::new();
    scene.push_rect(RectItem::filled(
        0.0,
        0.0,
        20.0,
        20.0,
        color_u8(30, 30, 30, 255),
    ));
    let mut r = RectItem::filled(4.0, 4.0, 12.0, 12.0, color_u8(220, 40, 40, 255));
    let (m, t) = paint::filter_matrix(&[style_core::Filter::Grayscale(1.0)]);
    assert_ne!(
        m,
        paint::FILTER_MATRIX_IDENTITY,
        "matrix should not be identity"
    );
    r.filter_matrix = m;
    r.filter_translation = t;
    scene.push_rect(r);

    let mut backend = paint_wgpu::WgpuBackend::new_headless(20, 20);
    backend.set_scale_factor(1.0);
    backend.present(&scene);
    let px = backend.read_pixels();
    let at = |x: u32, y: u32| -> [u8; 4] {
        let i = ((y * 20 + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    let [cr, cg, cb, ca] = at(10, 10);
    assert_eq!(ca, 255);
    // Grayscale of (220,40,40) should produce near-equal channels.
    let max = cr.max(cg).max(cb) as i32;
    let min = cr.min(cg).min(cb) as i32;
    assert!(
        max - min <= 2,
        "grayscale should be neutral, got {:?}",
        [cr, cg, cb]
    );
    // And it should be meaningfully bright (not black).
    assert!(cr > 50, "grayscale red should not be black: {cr}");
}

#[test]
fn square_boxes_cover_every_pixel_including_corners() {
    let mut backend = WgpuBackend::new_headless(48, 32);
    for (w, h, offset) in [
        (17, 20, 0.0),
        (18, 19, 0.0),
        (19, 21, 0.25),
        (16, 18, -0.25),
    ] {
        let mut scene = Scene::new();
        scene.push_rect(RectItem::filled(0.0, 0.0, 48.0, 32.0, [1.0; 4]));
        for (x, border) in [(4, 0), (25, 2)] {
            let mut rect = RectItem::filled(
                x as f32 + offset,
                5.0 + offset,
                w as f32,
                h as f32,
                color_u8(16, 48, 96, 255),
            );
            rect.border_width = border as f32;
            rect.border_color = [color_u8(8, 24, 40, 255); 4];
            scene.push_rect(rect);
        }
        backend.present(&scene);
        let img = (backend.read_pixels(), 48 * 4);
        for y in 0..32 {
            for x in 0..48 {
                let expected = if !(5..5 + h).contains(&y) {
                    [255; 4]
                } else if (4..4 + w).contains(&x) {
                    [16, 48, 96, 255]
                } else if (25..25 + w).contains(&x) {
                    if (27..25 + w - 2).contains(&x) && (7..5 + h - 2).contains(&y) {
                        [16, 48, 96, 255]
                    } else {
                        [8, 24, 40, 255]
                    }
                } else {
                    [255; 4]
                };
                assert_eq!(pixel(&img, x, y), expected, "{w}x{h} at ({x}, {y})");
            }
        }
    }
}

fn png_row(pixels: &[u8]) -> std::sync::Arc<Vec<u8>> {
    use image::ImageEncoder;
    let mut bytes = Vec::new();
    image::codecs::png::PngEncoder::new(&mut bytes)
        .write_image(
            pixels,
            (pixels.len() / 4) as u32,
            1,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    bytes.into()
}

#[test]
fn scaling_ignores_rgb_of_transparent_texels() {
    let mut scene = Scene::new();
    scene.push_rect(RectItem::filled(0., 0., 9., 9., color_u8(0, 0, 0, 255)));
    let bytes = png_row(&[255, 0, 0, 255, 0, 0, 255, 0]);
    scene.push_image(paint::ImageItem::plain(0., 0., 9., 9., bytes));
    let mut backend = WgpuBackend::new_headless(9, 9);
    backend.present(&scene);
    let pixels = backend.read_pixels();
    // Halfway between opaque red and transparent blue over black.
    let center = &pixels[40 * 4..41 * 4];
    assert!(
        center[0].abs_diff(128) <= 1 && center[1..] == [0, 0, 255],
        "{center:?}"
    );
}

#[test]
fn rounded_white_image_stays_white_over_white() {
    let mut scene = Scene::new();
    scene.push_rect(RectItem::filled(
        0.,
        0.,
        16.,
        16.,
        color_u8(255, 255, 255, 255),
    ));
    let mut image = paint::ImageItem::plain(0., 0., 16., 16., png_row(&[255; 4]));
    image.radius = [8.; 4];
    scene.push_image(image);
    let mut backend = WgpuBackend::new_headless(16, 16);
    backend.present(&scene);
    let pixels = backend.read_pixels();
    assert!(pixels.iter().all(|&channel| channel >= 254));
}

#[test]
fn fractional_square_image_has_no_edge_fade() {
    let mut scene = Scene::new();
    scene.push_rect(RectItem::filled(0., 0., 8., 8., color_u8(0, 0, 0, 255)));
    scene.push_image(paint::ImageItem::plain(
        0.25,
        0.25,
        7.,
        7.,
        png_row(&[255; 4]),
    ));
    let mut backend = WgpuBackend::new_headless(8, 8);
    backend.present(&scene);
    let pixels = backend.read_pixels();
    assert_eq!(&pixels[..4], &[255; 4]);
    assert_eq!(&pixels[7 * 4..8 * 4], &[0, 0, 0, 255]);
}

#[test]
fn mixed_border_widths_and_dashes_show_background_through_gaps() {
    use paint::BorderPattern::{Dashed, Solid};
    let mut backend = WgpuBackend::new_headless(100, 60);
    for radius in [0., 14.] {
        let mut scene = Scene::new();
        scene.push_rect(RectItem::filled(0., 0., 100., 60., [0., 1., 0., 1.]));
        let mut rect = RectItem::filled(0., 0., 100., 60., [1.; 4]);
        rect.radius = [radius; 4];
        rect.border_widths = Some([4., 9., 2., 0.]);
        rect.border_patterns = [Dashed, Solid, Solid, Solid];
        rect.border_color = [[1., 0., 0., 1.]; 4];
        rect.border_color[1] = [0., 0., 1., 1.];
        scene.push_rect(rect);
        backend.present(&scene);
        let img = (backend.read_pixels(), 400);
        let red = [255, 0, 0, 255];
        let blue = [0, 0, 255, 255];
        let white = [255; 4];
        for x in 16..84 {
            assert_eq!(pixel(&img, x, 4), white);
            assert_eq!(pixel(&img, x, 3), pixel(&img, x, 1));
        }
        let row: Vec<_> = (16..84).map(|x| pixel(&img, x, 1)).collect();
        assert!(row.windows(2).filter(|p| p == &[red, white]).count() >= 3);
        assert_eq!(pixel(&img, 90, 30), white);
        assert_eq!(pixel(&img, 91, 30), blue);
        assert_eq!(pixel(&img, 50, 57), white);
        assert_eq!(pixel(&img, 50, 58), red);
        assert_eq!(pixel(&img, 0, 30), white);
        if radius > 0.0 {
            assert_eq!(pixel(&img, 99, 0), [0, 255, 0, 255]);
            assert_eq!(pixel(&img, 96, 8), blue);
        }
    }
}

#[test]
fn translated_preview_matches_css_and_clears_without_stale_pixels() {
    let render = |transform: &str| {
        let mut window = ui::Window::from_html(&format!(
            r#"<style>body {{margin:0}} #clip {{width:60px;height:64px;overflow:hidden}}
            #panel {{width:40px;height:24px;background:red;transform:{transform}}}</style>
            <div id="clip"><div id="panel"></div></div>"#
        ));
        window.set_viewport(96., 64.);
        window.pump();
        window
    };
    let mut gpu = WgpuBackend::new_headless(96, 64);
    let mut window = render("rotate(90deg)");
    let panel = window.document().by_id("panel").unwrap();
    gpu.present(window.scene());
    let original = gpu.read_pixels();
    window.visual(panel).translate(36., 20.);
    gpu.present(window.scene());
    let preview = gpu.read_pixels();
    assert!(preview != original);
    let mut reference = render("translate(36px, 20px) rotate(90deg)");
    gpu.present(reference.scene());
    assert!(preview == gpu.read_pixels());
    window.visual(panel).clear();
    gpu.present(window.scene());
    assert!(original == gpu.read_pixels());
}

#[test]
fn resize_and_scale_changes_match_fresh_rendering() {
    let html = "<style>body{margin:0} div{width:50%;height:50vh;background:red;overflow:hidden}
        @media(min-width:100px){div{background:blue}}</style><div>Scale</div>";
    let mut window = ui::Window::from_html(html);
    let mut gpu = WgpuBackend::new_headless(96, 64);
    for (width, scale) in [(96, 1), (96, 2), (112, 2), (128, 2), (96, 1)] {
        let (w, h) = (width * scale, 64 * scale);
        window.set_viewport(width as f32, 64.);
        window.pump();
        gpu.set_scale_factor(scale as f32);
        gpu.set_viewport(w, h);
        gpu.present(window.scene());
        let pixels = gpu.read_pixels();

        let mut fresh = ui::Window::from_html(html);
        fresh.set_viewport(width as f32, 64.);
        fresh.pump();
        let mut reference = WgpuBackend::new_headless(w, h);
        reference.set_scale_factor(scale as f32);
        reference.present(fresh.scene());
        assert!(
            pixels == reference.read_pixels(),
            "width {width}, scale {scale}"
        );
        let offset = ((h / 2 - 1) * w + w / 2 - 1) as usize * 4;
        let channel = if width >= 100 { 2 } else { 0 };
        assert_eq!(pixels[offset + channel], 255);
    }
}

#[test]
fn translated_panel_matches_full_rebuild() {
    let html = "<style>body{margin:0;height:300px} #panel{width:80px;height:40px;background:red}
        #over{position:absolute;z-index:2;left:40px;top:15px;width:25px;height:25px;background:blue}
        #child{background:lime;width:100px;height:12px}</style>
        <div id=panel><div id=child></div>Hello</div><div id=over></div>";
    let mut cached = ui::Window::from_html(html);
    let mut reference = ui::Window::from_html(html);
    let mut gpu = WgpuBackend::new_headless(160, 96);
    for w in [&mut cached, &mut reference] {
        w.set_viewport(160., 96.);
        w.pump();
    }
    for step in 0..8 {
        for w in [&mut cached, &mut reference] {
            let panel = w.document().by_id("panel").unwrap();
            let child = w.document().by_id("child").unwrap();
            match step {
                2 => w.document().set_text_content(child, "New"),
                4 => w.document().scroll_page_by(0., 8.),
                6 => w
                    .document()
                    .set_attribute(panel, "style", "overflow:hidden"),
                _ => {}
            }
            w.visual(panel)
                .translate(5. + step as f32 * 4., 10.)
                .scale(1. + step as f32 * 0.02)
                .rotate(step as f32 * 2.);
        }
        // Clearing and restoring the override forces normal stacking and paint.
        let panel = reference.document().by_id("panel").unwrap();
        reference.visual(panel).clear();
        reference
            .visual(panel)
            .translate(5. + step as f32 * 4., 10.)
            .scale(1. + step as f32 * 0.02)
            .rotate(step as f32 * 2.);
        let before = cached.document().scene_reused_item_count();
        gpu.present(cached.scene());
        let pixels = gpu.read_pixels();
        gpu.present(reference.scene());
        assert!(pixels == gpu.read_pixels(), "step {step}");
        assert_eq!(
            cached.document().scene_reused_item_count() > before,
            matches!(step, 1 | 3 | 5)
        );
        assert_eq!(reference.document().scene_reused_item_count(), 0);
        for point in [(10., 12.), (50., 20.), (75., 10.), (115., 8.)] {
            assert_eq!(
                cached.hit_test(point),
                reference.hit_test(point),
                "step {step}, {point:?}"
            );
        }
    }
}

#[test]
fn retained_drag_transforms_match_rebuilds_across_endpoints_and_invalidation() {
    let html = r#"<style>
        body { margin: 0; }
        #first, #second { position: absolute; top: 16px; height: 24px; }
        #first { left: 10px; width: 70px; background: red; }
        #second { left: 10px; width: 15px; background: blue; }
        #overlay { position: absolute; z-index: 1; left: 40px; top: 24px; width: 12px;
                   height: 24px; background: lime; }
    </style>
    <div id=first></div><div id=overlay></div><div id=second></div>"#;
    let mut cached = ui::Window::from_html(html);
    let mut reference = ui::Window::from_html(html);
    let mut gpu = WgpuBackend::new_headless(160, 96);
    for w in [&mut cached, &mut reference] {
        w.set_viewport(160., 96.);
        for id in ["first", "second"] {
            let node = w.document().by_id(id).unwrap();
            w.motion(node).retain_transform(true);
        }
        w.scene();
    }

    for (step, fraction) in [0., 0.5, 1., 0.25, 0.5, 0.75, 0.25, 0., 0.5, 1., 0.25]
        .into_iter()
        .enumerate()
    {
        let reused = cached.document().scene_reused_item_count();
        let builds = cached.document().scene_build_count();
        for w in [&mut cached, &mut reference] {
            let first = w.document().by_id("first").unwrap();
            let second = w.document().by_id("second").unwrap();
            match step {
                3 => w.set_attribute(first, "style", "width: 90px; z-index: 2"),
                5 => w.set_attribute(first, "style", "width: 90px; overflow: hidden"),
                7 => w.set_attribute(first, "style", "width: 90px; filter: blur(1px)"),
                9 => w.remove_attribute(first, "style"),
                _ => {}
            }
            w.motion(first).horizontal(0., fraction);
            w.motion(second)
                .translate(70. * fraction, 0.)
                .rotate(20. * fraction);
        }
        let reused_items = match step {
            0 => 1,
            3 | 5..=9 => 0,
            _ => 2,
        };
        reference.request_repaint();
        gpu.present(cached.scene());
        let pixels = gpu.read_pixels();
        gpu.present(reference.scene());
        assert!(pixels == gpu.read_pixels(), "step {step}");
        if matches!(step, 0 | 2) {
            let pixel = (20 * 160 + 30) * 4;
            let expected = if step == 0 {
                [255; 4]
            } else {
                [255, 0, 0, 255]
            };
            assert_eq!(pixels[pixel..pixel + 4], expected);
        }
        assert_eq!(
            cached.document().scene_build_count(),
            builds + u64::from(reused_items == 0),
            "step {step}"
        );
        assert_eq!(
            cached.document().scene_reused_item_count(),
            reused + reused_items,
            "step {step}"
        );
        for point in [(12., 20.), (40., 25.), (68., 26.)] {
            assert_eq!(
                cached.hit_test(point),
                reference.hit_test(point),
                "step {step}, {point:?}"
            );
        }
    }
}

#[test]
#[ignore = "release headless frame timing"]
fn panel_frame_timing() {
    let html = format!(
        "<style>#panel{{width:200px}} .row{{height:10px;background:red}}</style><div id=panel>{}</div>",
        "<div class=row></div>".repeat(1000)
    );
    let mut windows = [(); 2].map(|_| {
        let mut w = ui::Window::from_html(&html);
        w.set_viewport(320., 240.);
        let panel = w.document().by_id("panel").unwrap();
        (w, panel)
    });
    let mut gpu = WgpuBackend::new_headless(320, 240);
    let mut samples = [Vec::new(), Vec::new()];
    for i in 0..220 {
        for mode in [i % 2, 1 - i % 2] {
            let (w, panel) = &mut windows[mode];
            let panel = *panel;
            if mode == 0 {
                w.visual(panel).clear();
            }
            let start = std::time::Instant::now();
            w.visual(panel).translate(1. + (i % 80) as f32, 1.);
            gpu.present(w.scene());
            std::hint::black_box(gpu.read_pixels());
            if i >= 20 {
                samples[mode].push(start.elapsed());
            }
        }
    }
    assert_eq!(windows[0].0.document().scene_reused_item_count(), 0);
    assert!(windows[1].0.document().scene_reused_item_count() >= 219_000);
    for (mode, mut times) in samples.into_iter().enumerate() {
        times.sort();
        eprintln!("reuse {mode} median {:?} p95 {:?}", times[100], times[190]);
    }
}

#[test]
fn anchored_motion_matches_css_at_midpoint() {
    use std::time::Duration;
    let build = |css: &str| {
        let mut w = ui::Window::from_html(&format!(
            r#"<div id="p" style="position:absolute;left:20px;top:20px;width:40px;height:20px;background:red;{css}"></div>"#
        ));
        w.set_viewport(96., 80.);
        w.advance_time(Duration::ZERO);
        w
    };
    let mut gpu = WgpuBackend::new_headless(96, 80);
    let mut w = build("");
    let p = w.document().by_id("p").unwrap();
    w.motion(p)
        .anchor(40., 30.)
        .animate()
        .translate(16., 16.)
        .rotate(180.)
        .scale(2.)
        .opacity(0.)
        .duration(Duration::from_millis(200))
        .ease(ui::Easing::Linear);
    w.advance_time(Duration::from_millis(100));
    gpu.present(w.scene());
    let sample = gpu.read_pixels();
    let mut reference = build("transform:translate(8px,8px) rotate(90deg) scale(1.5);opacity:0.5");
    gpu.present(reference.scene());
    assert!(sample == gpu.read_pixels());
}

#[test]
fn border_dots_double_bands_relief_and_ellipses() {
    use paint::BorderPattern::*;
    let mut backend = WgpuBackend::new_headless(100, 60);
    let mut render = |patterns, radius, radius_y| {
        let mut scene = Scene::new();
        scene.push_rect(RectItem::filled(0., 0., 100., 60., [0., 1., 0., 1.]));
        let mut r = RectItem::filled(0., 0., 100., 60., [1.; 4]);
        r.border_width = 9.;
        r.border_patterns = patterns;
        r.border_color = [[0.5, 0.5, 0.5, 1.]; 4];
        r.radius = radius;
        r.radius_y = radius_y;
        scene.push_rect(r);
        backend.present(&scene);
        (backend.read_pixels(), 400)
    };
    let img = render([Dotted, Double, Double, Double], [0.; 4], None);
    assert_eq!(pixel(&img, 1, 0), [255; 4]);
    assert!(pixel(&img, 4, 0)[0] < 200);
    assert!(pixel(&img, 1, 4)[0] < 200);
    assert_eq!(pixel(&img, 14, 4), [255; 4]);
    for x in [92, 98] {
        assert!(pixel(&img, x, 30)[0] < 200);
    }
    assert_eq!(pixel(&img, 95, 30), [255; 4]);
    let img = render([Groove, Inset, Ridge, Outset], [0.; 4], None);
    assert!(pixel(&img, 50, 1)[0] < pixel(&img, 50, 7)[0]);
    assert!(pixel(&img, 50, 58)[0] < pixel(&img, 50, 52)[0]);
    assert!(pixel(&img, 98, 30)[0] > pixel(&img, 50, 1)[0]);
    assert_eq!(pixel(&img, 1, 30), pixel(&img, 98, 30));
    let img = render([Double; 4], [40.; 4], Some([12.; 4]));
    assert_eq!(pixel(&img, 3, 1), [0, 255, 0, 255]);
    assert!(pixel(&img, 1, 12)[0] > 80);
    assert_eq!(pixel(&img, 4, 12), [255; 4]);
    assert!(pixel(&img, 7, 12)[0] < 200);
}
