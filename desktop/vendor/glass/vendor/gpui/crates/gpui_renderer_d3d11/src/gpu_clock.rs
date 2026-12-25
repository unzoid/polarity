use std::collections::VecDeque;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use gpui::frame_costs;
use windows::Win32::Foundation::S_OK;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_ASYNC_GETDATA_DONOTFLUSH, D3D11_QUERY, D3D11_QUERY_DATA_TIMESTAMP_DISJOINT,
    D3D11_QUERY_DESC, D3D11_QUERY_TIMESTAMP, D3D11_QUERY_TIMESTAMP_DISJOINT, ID3D11Asynchronous,
    ID3D11DeviceContext, ID3D11Query,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter1, IDXGIAdapter3,
};
use windows::core::Interface;

/// Frames the GPU may be behind with. Later ones are left out.
const PENDING: usize = 8;
const MEMORY_EVERY: Duration = Duration::from_millis(250);

/// What is recorded around one frame.
pub(crate) struct Lap {
    /// Makes the timestamps comparable and reports their frequency.
    disjoint: ID3D11Query,
    start: ID3D11Query,
    end: ID3D11Query,
}

/// Tells [`frame_costs`] how long the GPU takes for each frame, and how much memory it has given.
/// Drawing never waits for that.
#[derive(Default)]
pub(crate) struct GpuClock {
    /// Not read yet, in the order they were submitted.
    pending: VecDeque<Lap>,
    free: Vec<Lap>,
    memory_at: Option<Instant>,
}

impl GpuClock {
    /// Called before a frame is drawn. `None` if nobody wants to know, or it can't be measured.
    pub(crate) fn begin(&mut self, context: &ID3D11DeviceContext) -> Option<Lap> {
        if !frame_costs::is_on() || self.pending.len() >= PENDING {
            return None;
        }
        let lap = self.free.pop().or_else(|| {
            create(context)
                .inspect_err(|error| log::debug!("the GPU can't be measured: {error:#}"))
                .ok()
        })?;
        // SAFETY: the queries belong to this context's device, and `end` ends them.
        unsafe {
            context.Begin(&lap.disjoint);
            context.End(&lap.start);
        }
        Some(lap)
    }

    /// Called when all of the frame is recorded.
    pub(crate) fn end(&mut self, lap: Lap, context: &ID3D11DeviceContext) {
        // SAFETY: `begin` began these queries on this context.
        unsafe {
            context.End(&lap.end);
            context.End(&lap.disjoint);
        }
        self.pending.push_back(lap);
    }

    /// Reads what is there by now.
    pub(crate) fn read(&mut self, context: &ID3D11DeviceContext, adapter: &IDXGIAdapter1) {
        while let Some(lap) = self.pending.front() {
            match read(lap, context) {
                Ok(Some(time)) => time.into_iter().for_each(frame_costs::tell_gpu),
                Ok(None) => break,
                Err(error) => log::debug!("the GPU did not tell its time: {error:#}"),
            }
            self.free.extend(self.pending.pop_front());
        }
        if frame_costs::is_on() && self.memory_at.is_none_or(|at| at.elapsed() >= MEMORY_EVERY) {
            self.memory_at = Some(Instant::now());
            if let Ok(adapter) = adapter.cast::<IDXGIAdapter3>() {
                let mut memory = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
                // SAFETY: `memory` lives for the whole call.
                let told = unsafe {
                    adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut memory)
                };
                if told.is_ok() {
                    frame_costs::tell_gpu_memory(memory.CurrentUsage);
                }
            }
        }
    }
}

fn create(context: &ID3D11DeviceContext) -> Result<Lap> {
    // SAFETY: every device context belongs to a device.
    let device = unsafe { context.GetDevice() }?;
    let create = |query: D3D11_QUERY| -> Result<ID3D11Query> {
        let desc = D3D11_QUERY_DESC {
            Query: query,
            MiscFlags: 0,
        };
        let mut query = None;
        // SAFETY: `desc` is a valid query description, and the new query is written to `query`.
        unsafe { device.CreateQuery(&desc, Some(&mut query))? };
        query.context("creating GPU frame query")
    };
    Ok(Lap {
        disjoint: create(D3D11_QUERY_TIMESTAMP_DISJOINT)?,
        start: create(D3D11_QUERY_TIMESTAMP)?,
        end: create(D3D11_QUERY_TIMESTAMP)?,
    })
}

/// `None` while the GPU is still at it, and `Some(None)` if its clock changed meanwhile.
fn read(lap: &Lap, context: &ID3D11DeviceContext) -> Result<Option<Option<Duration>>> {
    // The disjoint query ends last, so once it's ready the others are too.
    let Some(disjoint) =
        query_data::<D3D11_QUERY_DATA_TIMESTAMP_DISJOINT>(&lap.disjoint, context)?
    else {
        return Ok(None);
    };
    let start = query_data::<u64>(&lap.start, context)?;
    let end = query_data::<u64>(&lap.end, context)?;
    let (Some(start), Some(end)) = (start, end) else {
        return Ok(None);
    };
    let is_sound = !disjoint.Disjoint.as_bool() && disjoint.Frequency > 0 && end >= start;
    Ok(Some(is_sound.then(|| {
        Duration::from_secs_f64((end - start) as f64 / disjoint.Frequency as f64)
    })))
}

/// Returns a query's result, or `None` while the GPU is still working on it.
fn query_data<T: Default>(query: &ID3D11Query, context: &ID3D11DeviceContext) -> Result<Option<T>> {
    let mut data = T::default();
    let query: ID3D11Asynchronous = query.cast()?;
    // SAFETY: `data` is the result type of this query, and lives for the whole call. The wrapper in
    // `windows` maps `S_FALSE` (not ready yet) to `Ok`, so this calls through the vtable to see it.
    let result = unsafe {
        (Interface::vtable(context).GetData)(
            Interface::as_raw(context),
            query.as_raw(),
            (&raw mut data).cast(),
            std::mem::size_of::<T>() as u32,
            D3D11_ASYNC_GETDATA_DONOTFLUSH.0 as u32,
        )
    };
    result.ok().context("reading GPU frame query")?;
    Ok((result == S_OK).then_some(data))
}
