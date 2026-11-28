//! GPU timestamps for internal submission work, read only after its fence.
use super::*;
const COUNT: u32 = 8;
pub(super) struct Phases {
    heap: ID3D12QueryHeap,
    back: ID3D12Resource,
    labels: Vec<&'static str>,
    open: bool,
}
impl Phases {
    pub(super) fn new(device: &ID3D12Device) -> Option<Self> {
        if !timing() { return None; }
        let mut heap = None;
        let mut back = None;
        // SAFETY: output COM objects are initialized by D3D12.
        unsafe {
            device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC {
                Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: COUNT, NodeMask: 0,
            }, &mut heap).ok()?;
            device.CreateCommittedResource(
                &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() },
                D3D12_HEAP_FLAG_NONE,
                &D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER, Width: u64::from(COUNT) * 8,
                    Height: 1, DepthOrArraySize: 1, MipLevels: 1,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR, ..Default::default()
                }, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut back,
            ).ok()?;
        }
        Some(Self { heap: heap?, back: back?, labels: Vec::new(), open: false })
    }
    pub(super) fn begin(&mut self, list: &ID3D12GraphicsCommandList, label: &'static str) {
        if self.open || self.labels.len() * 2 >= COUNT as usize { return; }
        let at = self.labels.len() as u32 * 2;
        self.labels.push(label);
        self.open = true;
        // SAFETY: each query index belongs to this plan and is used once.
        unsafe { list.EndQuery(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, at); }
    }
    pub(super) fn end(&mut self, list: &ID3D12GraphicsCommandList) {
        if !self.open { return; }
        let at = (self.labels.len() as u32 - 1) * 2;
        // SAFETY: the pair's first timestamp was recorded on this same list.
        unsafe {
            list.EndQuery(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, at + 1);
            list.ResolveQueryData(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, at, 2, &self.back, u64::from(at) * 8);
        }
        self.open = false;
    }
    /// Caller has observed the plan's GPU completion fence.
    pub(super) fn read(&self, queue: &ID3D12CommandQueue) {
        if self.open || self.labels.is_empty() { return; }
        // SAFETY: plan resources remain alive and the fence has completed.
        unsafe {
            let Ok(hz) = queue.GetTimestampFrequency() else { return; };
            if hz == 0 { return; }
            let mut data = std::ptr::null_mut();
            let range = D3D12_RANGE { Begin: 0, End: self.labels.len() * 16 };
            if self.back.Map(0, Some(&range), Some(&mut data)).is_err() { return; }
            let stamps = std::slice::from_raw_parts(data.cast::<u64>(), self.labels.len() * 2);
            for (i, label) in self.labels.iter().enumerate() {
                let ms = stamps[2*i+1].saturating_sub(stamps[2*i]) as f64 * 1e3 / hz as f64;
                crate::copystat::command_took(label, ms);
            }
            self.back.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
        }
    }
}
#[cfg(test)]
mod tests {
    use windows::Win32::Graphics::Direct3D12::D3D12_RANGE;
    #[test]
    #[ignore = "requires VICTORY_GPU_TIMING=1 and a D3D12 device"]
    fn four_internal_phases_resolve_after_their_lists_finish() {
        let host = super::super::host().expect("D3D12 host");
        let mut phases = super::Phases::new(&host.device).expect("enable VICTORY_GPU_TIMING=1");
        for labels in [["emulator patch", "emulator upload", "emulator hash"].as_slice(), ["emulator compare"].as_slice()] {
            let list = host.new_list().unwrap();
            for label in labels {
                list.note_op(|| label.to_string());
                phases.begin(&list.list, label);
                phases.end(&list.list);
            }
            // Timing alone must keep command notes even when DRED is off.
            assert_eq!(list.notes.lock().unwrap().len(), labels.len());
            list.close();
            host.execute(&[&list]);
            let hz = unsafe { host.queue.GetTimestampFrequency().unwrap() };
            assert_eq!(list.slowest(hz, usize::MAX).len(), labels.len());
            list.reset();
        }
        assert_eq!(phases.labels.len(), 4);
        unsafe {
            let mut data = std::ptr::null_mut();
            phases.back.Map(0, Some(&D3D12_RANGE { Begin: 0, End: 64 }), Some(&mut data)).unwrap();
            let stamps = std::slice::from_raw_parts(data.cast::<u64>(), 8);
            for pair in stamps.chunks_exact(2) { assert!(pair[0] > 0 && pair[1] >= pair[0], "{pair:?}"); }
            phases.back.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
        }
        phases.read(&host.queue);
    }
}
