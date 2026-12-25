use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use gpui::frame_costs;

use crate::wgpu_renderer::FrameQueries;

/// Frames the GPU may be behind with. Later ones are left out.
const PENDING: usize = 6;
/// Render passes a frame can have. One with more of them is left out.
const PASSES: u32 = 32;
const SIZE: u64 = PASSES as u64 * 2 * size_of::<u64>() as u64;

const WAITS: u8 = 0;
const IS_THERE: u8 = 1;
const FAILED: u8 = 2;

/// What is recorded around the render passes of one frame.
pub(crate) struct Lap {
    set: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    read: wgpu::Buffer,
    passes: u32,
    state: Arc<AtomicU8>,
}

impl FrameQueries for Lap {
    fn timestamp_writes(&mut self) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        let index = self.passes;
        self.passes += 1;
        (index < PASSES).then(|| wgpu::RenderPassTimestampWrites {
            query_set: &self.set,
            beginning_of_pass_write_index: Some(index * 2),
            end_of_pass_write_index: Some(index * 2 + 1),
        })
    }

    fn pass_began(&mut self, _: &mut wgpu::RenderPass<'_>) {}

    fn pass_ending(&mut self, _: &mut wgpu::RenderPass<'_>) {}
}

/// Tells [`frame_costs`] how long the GPU takes for each frame. Drawing never waits for that.
#[derive(Default)]
pub(crate) struct GpuClock {
    /// Not read yet, in the order they were submitted.
    pending: VecDeque<Lap>,
    free: Vec<Lap>,
}

impl GpuClock {
    /// Called before a frame is drawn. `None` if nobody wants to know, or it can't be measured.
    pub(crate) fn begin(&mut self, device: &wgpu::Device) -> Option<Lap> {
        if !frame_costs::is_on()
            || self.pending.len() >= PENDING
            || !device.features().contains(wgpu::Features::TIMESTAMP_QUERY)
        {
            return None;
        }
        let mut lap = self.free.pop().unwrap_or_else(|| create(device));
        lap.passes = 0;
        lap.state = Arc::new(AtomicU8::new(WAITS));
        Some(lap)
    }

    /// Called when the frame was submitted. Reads what is there of the frames before it.
    pub(crate) fn end(&mut self, lap: Option<Lap>, device: &wgpu::Device, queue: &wgpu::Queue) {
        if let Some(lap) = lap {
            if (1..=PASSES).contains(&lap.passes) {
                submit(&lap, device, queue);
                self.pending.push_back(lap);
            } else {
                self.free.push(lap);
            }
        }
        if self.pending.is_empty() {
            return;
        }
        if let Err(error) = device.poll(wgpu::PollType::Poll) {
            log::debug!("the GPU did not tell its time: {error}");
        }
        while let Some(lap) = self
            .pending
            .pop_front_if(|lap| lap.state.load(Ordering::Acquire) != WAITS)
        {
            // One that could not be read may still be at it, so it is not used again.
            if lap.state.load(Ordering::Acquire) == FAILED {
                continue;
            }
            if let Some(time) = read(&lap, queue.get_timestamp_period()) {
                frame_costs::tell_gpu(time);
            }
            lap.read.unmap();
            self.free.push(lap);
        }
    }
}

fn create(device: &wgpu::Device) -> Lap {
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gpu_clock_buffer"),
            size: SIZE,
            usage,
            mapped_at_creation: false,
        })
    };
    Lap {
        set: device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("gpu_clock_queries"),
            ty: wgpu::QueryType::Timestamp,
            count: PASSES * 2,
        }),
        resolved: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
        read: buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ),
        passes: 0,
        state: Arc::default(),
    }
}

fn submit(lap: &Lap, device: &wgpu::Device, queue: &wgpu::Queue) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("gpu_clock_encoder"),
    });
    encoder.resolve_query_set(&lap.set, 0..lap.passes * 2, &lap.resolved, 0);
    encoder.copy_buffer_to_buffer(&lap.resolved, 0, &lap.read, 0, SIZE);
    queue.submit(std::iter::once(encoder.finish()));
    let state = lap.state.clone();
    lap.read
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let told = if result.is_ok() { IS_THERE } else { FAILED };
            state.store(told, Ordering::Release);
        });
}

/// From the begin of the first pass to the end of the last one.
fn read(lap: &Lap, nanoseconds_per_tick: f32) -> Option<Duration> {
    let bytes = lap.read.slice(..).get_mapped_range().ok()?;
    let ticks: &[u64] = bytemuck::cast_slice(&bytes);
    let ticks = &ticks[..lap.passes as usize * 2];
    let begin = ticks.iter().step_by(2).min()?;
    let end = ticks.iter().skip(1).step_by(2).max()?;
    let nanoseconds = end.checked_sub(*begin)? as f64 * f64::from(nanoseconds_per_tick);
    (*begin > 0).then(|| Duration::from_nanos(nanoseconds as u64))
}
