//! Real GPU timing using Direct3D 11 timestamp disjoint queries.

use windows::Win32::Graphics::Direct3D11::{
    D3D11_ASYNC_GETDATA_DONOTFLUSH, D3D11_QUERY_DATA_TIMESTAMP_DISJOINT, D3D11_QUERY_DESC,
    D3D11_QUERY_TIMESTAMP, D3D11_QUERY_TIMESTAMP_DISJOINT, ID3D11Device, ID3D11DeviceContext,
    ID3D11Query,
};

struct Queries {
    disjoint: ID3D11Query,
    start: ID3D11Query,
    end: ID3D11Query,
}

pub struct GpuTimer {
    queries: Option<Queries>,
    pending: bool,
    last_ns: Option<u64>,
}

impl GpuTimer {
    pub fn new(device: &ID3D11Device) -> Self {
        let queries = Self::make_queries(device);
        Self {
            queries,
            pending: false,
            last_ns: None,
        }
    }

    fn make_queries(device: &ID3D11Device) -> Option<Queries> {
        let create = |query| -> Option<ID3D11Query> {
            let desc = D3D11_QUERY_DESC {
                Query: query,
                MiscFlags: 0,
            };
            let mut out = None;
            unsafe { device.CreateQuery(&desc, Some(&mut out)) }.ok()?;
            out
        };
        Some(Queries {
            disjoint: create(D3D11_QUERY_TIMESTAMP_DISJOINT)?,
            start: create(D3D11_QUERY_TIMESTAMP)?,
            end: create(D3D11_QUERY_TIMESTAMP)?,
        })
    }

    pub fn is_available(&self) -> bool {
        self.queries.is_some()
    }

    pub fn resync(&mut self, _device: &ID3D11Device) {}

    pub fn ns_per_tick(&self) -> f64 {
        1.0
    }

    pub fn gpu_to_cpu(&self, _gpu: u64) -> Option<u64> {
        None
    }

    pub fn begin(&mut self, ctx: &ID3D11DeviceContext) {
        let Some(q) = &self.queries else {
            return;
        };
        unsafe {
            ctx.Begin(&q.disjoint);
            ctx.End(&q.start);
        }
        self.pending = false;
    }

    pub fn end(&mut self, ctx: &ID3D11DeviceContext) {
        let Some(q) = &self.queries else {
            return;
        };
        unsafe {
            ctx.End(&q.end);
            ctx.End(&q.disjoint);
        }
        self.pending = true;
    }

    pub fn resolve(&mut self, ctx: &ID3D11DeviceContext) -> Option<u64> {
        if !self.pending {
            return self.last_ns;
        }
        let q = self.queries.as_ref()?;
        let mut disjoint = D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default();
        let mut start = 0u64;
        let mut end = 0u64;

        let flags = D3D11_ASYNC_GETDATA_DONOTFLUSH.0 as u32;
        let hr_d = unsafe {
            ctx.GetData(
                &q.disjoint,
                Some((&mut disjoint as *mut D3D11_QUERY_DATA_TIMESTAMP_DISJOINT).cast()),
                size_of::<D3D11_QUERY_DATA_TIMESTAMP_DISJOINT>() as u32,
                flags,
            )
        };
        let hr_s = unsafe {
            ctx.GetData(
                &q.start,
                Some((&mut start as *mut u64).cast()),
                size_of::<u64>() as u32,
                flags,
            )
        };
        let hr_e = unsafe {
            ctx.GetData(
                &q.end,
                Some((&mut end as *mut u64).cast()),
                size_of::<u64>() as u32,
                flags,
            )
        };
        if hr_d.is_err() || hr_s.is_err() || hr_e.is_err() {
            return None;
        }
        self.pending = false;

        if disjoint.Disjoint.as_bool() || disjoint.Frequency == 0 || end <= start {
            self.last_ns = None;
            return None;
        }
        let ticks = end - start;
        let ns = (ticks as f64 * 1_000_000_000.0 / disjoint.Frequency as f64) as u64;
        self.last_ns = Some(ns);
        self.last_ns
    }

    pub fn last_ms(&self) -> Option<f64> {
        self.last_ns.map(|ns| ns as f64 / 1_000_000.0)
    }
}
