use serde::de::{SeqAccess, Visitor};
use serde::ser::SerializeSeq;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt::{self, Write as _};
use std::sync::atomic::{AtomicU64, Ordering};

/// Monotonic store identifier so two distinct `RowStore` instances never share
/// a `cache_ptr()` even if the allocator reuses the exact same `spans` address.
static NEXT_STORE_ID: AtomicU64 = AtomicU64::new(1);

#[inline]
fn next_store_id() -> u64 {
    NEXT_STORE_ID.fetch_add(1, Ordering::Relaxed)
}

/// Sentinel `len` marking SQL `NULL` in [`CellSpan`].
const NULL_LEN: u32 = u32::MAX;

/// Compact 8-byte descriptor referencing a UTF-8 slice inside [`RowStore::arena`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CellSpan {
    start: u32,
    len: u32,
}

impl CellSpan {
    const NULL: Self = Self {
        start: 0,
        len: NULL_LEN,
    };

    #[inline]
    fn is_null(self) -> bool {
        self.len == NULL_LEN
    }

    #[inline]
    fn slice(self, arena: &str) -> Option<&str> {
        if self.is_null() {
            return None;
        }
        let start = self.start as usize;
        let end = start.checked_add(self.len as usize)?;
        arena.get(start..end)
    }
}

/// Memory-compact, cache-friendly tabular row store backed by a single UTF-8
/// byte arena and a flat span array.
///
/// Compared to `Vec<Vec<Option<String>>>`, storing a 10,000 × 20 result set
/// reduces heap allocations from ~210,000 to **3** and cuts resident memory by
/// ~65–75% while enabling O(1) drop and cache-linear scans.
pub struct RowStore {
    arena: String,
    spans: Vec<CellSpan>,
    /// Row boundary offsets into `spans`. Empty when 0 rows (zero heap allocs);
    /// otherwise `row_offsets.len() == num_rows + 1` with `row_offsets[0] == 0`.
    row_offsets: Vec<u32>,
    /// Unique per-instance identity preventing ABA cache collisions on heap reuse.
    store_id: u64,
    /// Monotonic mutation counter for O(1) UI cache invalidation.
    rev: u64,
}

impl Default for RowStore {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl Clone for RowStore {
    fn clone(&self) -> Self {
        Self {
            arena: self.arena.clone(),
            spans: self.spans.clone(),
            row_offsets: self.row_offsets.clone(),
            store_id: next_store_id(),
            rev: self.rev,
        }
    }
}

impl RowStore {
    #[inline]
    pub fn new() -> Self {
        Self {
            arena: String::new(),
            spans: Vec::new(),
            row_offsets: Vec::new(),
            store_id: next_store_id(),
            rev: 0,
        }
    }

    /// Pre-allocate storage for an expected row count, column count, and arena bytes.
    pub fn with_capacity(rows: usize, cols_per_row: usize, arena_bytes: usize) -> Self {
        let mut row_offsets = Vec::with_capacity(if rows > 0 { rows + 1 } else { 0 });
        if rows > 0 {
            row_offsets.push(0);
        }
        Self {
            arena: String::with_capacity(arena_bytes),
            spans: Vec::with_capacity(rows.saturating_mul(cols_per_row)),
            row_offsets,
            store_id: next_store_id(),
            rev: 0,
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.row_offsets.len().saturating_sub(1)
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Monotonic revision bumped on every mutation; safe cache key alongside `len()`.
    #[inline]
    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// Combined identity token for UI render caches derived from `(store_id, rev)`.
    /// Immune to allocator ABA pointer reuse when a query result is replaced.
    #[inline]
    pub fn cache_ptr(&self) -> usize {
        let mixed = self
            .store_id
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            .rotate_left(17)
            ^ self.rev.wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed as usize
    }

    /// Raw pointer to the backing span buffer (used alongside `len()`/`rev()`).
    #[inline]
    pub fn as_ptr(&self) -> *const u8 {
        self.spans.as_ptr() as *const u8
    }

    /// Total estimated heap bytes currently allocated by this store.
    pub fn estimated_heap_bytes(&self) -> usize {
        self.arena.capacity()
            + self.spans.capacity() * std::mem::size_of::<CellSpan>()
            + self.row_offsets.capacity() * std::mem::size_of::<u32>()
    }

    pub fn clear(&mut self) {
        self.arena.clear();
        self.spans.clear();
        self.row_offsets.clear();
        self.rev = self.rev.wrapping_add(1);
    }

    pub fn shrink_to_fit(&mut self) {
        self.arena.shrink_to_fit();
        self.spans.shrink_to_fit();
        self.row_offsets.shrink_to_fit();
    }

    pub fn truncate(&mut self, row_count: usize) {
        if row_count == 0 {
            self.clear();
            return;
        }
        if row_count < self.len() {
            let span_end = self.row_offsets[row_count] as usize;
            self.spans.truncate(span_end);
            self.row_offsets.truncate(row_count + 1);
            self.rev = self.rev.wrapping_add(1);
        }
    }

    #[inline]
    fn append_str(&mut self, s: &str) -> CellSpan {
        if s.is_empty() {
            return CellSpan { start: 0, len: 0 };
        }
        let max_arena = u32::MAX as usize - 1;
        let start = self.arena.len();
        let len = s.len();
        if start
            .checked_add(len)
            .is_some_and(|end| end <= max_arena)
        {
            self.arena.push_str(s);
            return CellSpan {
                start: start as u32,
                len: len as u32,
            };
        }
        // Fallback if arena ever approaches 4 GiB: truncate cell to a valid UTF-8
        // boundary rather than panicking or turning a non-null string into NULL.
        let avail = max_arena.saturating_sub(start);
        let mut cut = avail.min(len);
        while cut > 0 && !s.is_char_boundary(cut) {
            cut -= 1;
        }
        if cut == 0 {
            return CellSpan { start: 0, len: 0 };
        }
        self.arena.push_str(&s[..cut]);
        CellSpan {
            start: start as u32,
            len: cut as u32,
        }
    }

    /// Begin streaming a new row directly into the arena without allocating
    /// an intermediate `Vec<Option<String>>`. Call [`RowBuilder::finish`] or drop it.
    #[inline]
    pub fn begin_row(&mut self) -> RowBuilder<'_> {
        if self.row_offsets.is_empty() {
            self.row_offsets.push(0);
        }
        RowBuilder {
            store: self,
            finished: false,
        }
    }

    /// Push a row from an iterator of `Option<&str>` or `Option<String>`.
    pub fn push_row_iter<I, S>(&mut self, cells: I)
    where
        I: IntoIterator<Item = Option<S>>,
        S: AsRef<str>,
    {
        if self.row_offsets.is_empty() {
            self.row_offsets.push(0);
        }
        for cell in cells {
            let span = match cell {
                Some(s) => self.append_str(s.as_ref()),
                None => CellSpan::NULL,
            };
            self.spans.push(span);
        }
        self.row_offsets.push(self.spans.len() as u32);
        self.rev = self.rev.wrapping_add(1);
    }

    /// Push a row from an owned `Vec<Option<String>>` (or any slice of `Option<String>`).
    #[inline]
    pub fn push_row(&mut self, row: impl AsRef<[Option<String>]>) {
        self.push_row_iter(row.as_ref().iter().map(|c| c.as_deref()));
    }

    /// Push a copy of an existing [`RowRef`] (from another store).
    pub fn push_row_ref(&mut self, row: RowRef<'_>) {
        self.push_row_iter(row.iter());
    }

    /// Bulk-append all rows from `other` with a single arena copy and span shift.
    pub fn extend_store(&mut self, other: &RowStore) {
        if other.is_empty() {
            return;
        }
        let arena_base = self.arena.len();
        let span_base = self.spans.len();
        if arena_base
            .checked_add(other.arena.len())
            .is_some_and(|total| total <= u32::MAX as usize - 1)
            && span_base
                .checked_add(other.spans.len())
                .is_some_and(|total| total <= u32::MAX as usize)
        {
            let arena_base_u32 = arena_base as u32;
            let span_base_u32 = span_base as u32;
            if self.row_offsets.is_empty() {
                self.row_offsets.push(0);
            }
            self.arena.push_str(&other.arena);
            self.spans.reserve(other.spans.len());
            for &sp in &other.spans {
                if sp.is_null() || sp.len == 0 {
                    self.spans.push(sp);
                } else {
                    self.spans.push(CellSpan {
                        start: sp.start + arena_base_u32,
                        len: sp.len,
                    });
                }
            }
            self.row_offsets.reserve(other.len());
            for &off in &other.row_offsets[1..] {
                self.row_offsets.push(off + span_base_u32);
            }
            self.rev = self.rev.wrapping_add(1);
            return;
        }
        // Safe fallback for very large arenas
        for row in other.iter() {
            self.push_row_ref(row);
        }
    }

    /// Borrow row `row_idx` without allocating.
    #[inline]
    pub fn get(&self, row_idx: usize) -> Option<RowRef<'_>> {
        if row_idx >= self.len() {
            return None;
        }
        let start = self.row_offsets[row_idx] as usize;
        let end = self.row_offsets[row_idx + 1] as usize;
        Some(RowRef {
            arena: &self.arena,
            spans: &self.spans[start..end],
        })
    }

    /// Alias for [`Self::get`].
    #[inline]
    pub fn row(&self, row_idx: usize) -> Option<RowRef<'_>> {
        self.get(row_idx)
    }

    /// Borrow the first row, if any.
    #[inline]
    pub fn first(&self) -> Option<RowRef<'_>> {
        self.get(0)
    }

    /// Alias for [`Self::push_row`].
    #[inline]
    pub fn push(&mut self, row: impl AsRef<[Option<String>]>) {
        self.push_row(row);
    }

    /// Direct flattened cell lookup (`None` for out-of-bounds OR SQL `NULL`).
    #[inline]
    pub fn cell(&self, row_idx: usize, col_idx: usize) -> Option<&str> {
        self.get(row_idx)?.cell(col_idx)
    }

    /// Direct cell lookup distinguishing out-of-bounds (`None`) from SQL `NULL` (`Some(None)`).
    #[inline]
    pub fn cell_opt(&self, row_idx: usize, col_idx: usize) -> Option<Option<&str>> {
        self.get(row_idx)?.get(col_idx)
    }

    /// Update a single cell in-place. Returns `false` if `(row_idx, col_idx)` is out of bounds.
    pub fn set_cell(&mut self, row_idx: usize, col_idx: usize, value: Option<&str>) -> bool {
        if row_idx >= self.len() {
            return false;
        }
        let start = self.row_offsets[row_idx] as usize;
        let end = self.row_offsets[row_idx + 1] as usize;
        if col_idx >= end.saturating_sub(start) {
            return false;
        }
        let abs_idx = start + col_idx;
        let new_span = match value {
            None => CellSpan::NULL,
            Some(s) => {
                // Fast path: unchanged value
                if self.spans[abs_idx].slice(&self.arena) == Some(s) {
                    return true;
                }
                self.append_str(s)
            }
        };
        self.spans[abs_idx] = new_span;
        self.rev = self.rev.wrapping_add(1);
        true
    }

    #[inline]
    pub fn iter(&self) -> RowStoreIter<'_> {
        RowStoreIter {
            store: self,
            idx: 0,
            end: self.len(),
        }
    }

    /// Materialize all rows into nested owned vectors (for export/tests/interop).
    pub fn to_owned_vecs(&self) -> Vec<Vec<Option<String>>> {
        self.iter().map(|r| r.to_owned_vec()).collect()
    }

    /// Build a `RowStore` from owned row vectors, pre-sizing the arena in one pass.
    pub fn from_vecs(rows: Vec<Vec<Option<String>>>) -> Self {
        if rows.is_empty() {
            return Self::new();
        }
        let num_rows = rows.len();
        let mut total_cells = 0usize;
        let mut total_bytes = 0usize;
        for r in &rows {
            total_cells += r.len();
            for s in r.iter().flatten() {
                total_bytes += s.len();
            }
        }
        let mut store = Self {
            arena: String::with_capacity(total_bytes),
            spans: Vec::with_capacity(total_cells),
            row_offsets: Vec::with_capacity(num_rows + 1),
            store_id: next_store_id(),
            rev: 0,
        };
        store.row_offsets.push(0);
        for r in rows {
            for c in r {
                let span = match c {
                    Some(s) => store.append_str(&s),
                    None => CellSpan::NULL,
                };
                store.spans.push(span);
            }
            store.row_offsets.push(store.spans.len() as u32);
        }
        store.rev = 1;
        store
    }
}

/// Zero-allocation streaming row builder writing cell bytes directly into [`RowStore::arena`].
pub struct RowBuilder<'a> {
    store: &'a mut RowStore,
    finished: bool,
}

impl<'a> RowBuilder<'a> {
    #[inline]
    pub fn push_null(&mut self) {
        self.store.spans.push(CellSpan::NULL);
    }

    #[inline]
    pub fn push_str(&mut self, s: &str) {
        let span = self.store.append_str(s);
        self.store.spans.push(span);
    }

    #[inline]
    pub fn push_opt(&mut self, val: Option<&str>) {
        match val {
            Some(s) => self.push_str(s),
            None => self.push_null(),
        }
    }

    /// Format any `Display` value (numbers, dates, UUIDs, etc.) directly into
    /// the arena without allocating an intermediate `String`.
    #[inline]
    pub fn push_display(&mut self, val: impl fmt::Display) {
        let max_arena = u32::MAX as usize - 1;
        let start = self.store.arena.len();
        let _ = write!(self.store.arena, "{val}");
        let end = self.store.arena.len();
        let len = end - start;
        if len == 0 {
            self.store.spans.push(CellSpan { start: 0, len: 0 });
        } else if end <= max_arena {
            self.store.spans.push(CellSpan {
                start: start as u32,
                len: len as u32,
            });
        } else {
            // Truncate cleanly to a valid UTF-8 boundary instead of silently turning into NULL.
            let mut cut = max_arena.saturating_sub(start);
            while cut > 0 && !self.store.arena.is_char_boundary(start + cut) {
                cut -= 1;
            }
            self.store.arena.truncate(start + cut);
            if cut == 0 {
                self.store.spans.push(CellSpan { start: 0, len: 0 });
            } else {
                self.store.spans.push(CellSpan {
                    start: start as u32,
                    len: cut as u32,
                });
            }
        }
    }

    /// Finish the row and commit its end offset.
    #[inline]
    pub fn finish(mut self) {
        self.commit();
    }

    #[inline]
    fn commit(&mut self) {
        if !self.finished {
            self.finished = true;
            self.store.row_offsets.push(self.store.spans.len() as u32);
            self.store.rev = self.store.rev.wrapping_add(1);
        }
    }
}

impl Drop for RowBuilder<'_> {
    #[inline]
    fn drop(&mut self) {
        self.commit();
    }
}

/// Borrowed view over a single row inside a [`RowStore`].
#[derive(Clone, Copy)]
pub struct RowRef<'a> {
    arena: &'a str,
    spans: &'a [CellSpan],
}

impl<'a> RowRef<'a> {
    #[inline]
    pub fn len(&self) -> usize {
        self.spans.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    /// Returns `None` if `col_idx` is out of bounds, `Some(None)` for SQL `NULL`,
    /// or `Some(Some(&str))` for a non-null cell.
    #[inline]
    pub fn get(&self, col_idx: usize) -> Option<Option<&'a str>> {
        self.spans.get(col_idx).map(|sp| sp.slice(self.arena))
    }

    /// Returns the first cell of the row, if any.
    #[inline]
    pub fn first(&self) -> Option<Option<&'a str>> {
        self.get(0)
    }

    /// Flattened lookup returning `Some(&str)` if in-bounds and non-null, else `None`.
    #[inline]
    pub fn cell(&self, col_idx: usize) -> Option<&'a str> {
        self.spans.get(col_idx).and_then(|sp| sp.slice(self.arena))
    }

    #[inline]
    pub fn iter(&self) -> RowRefIter<'a> {
        RowRefIter {
            arena: self.arena,
            spans: self.spans.iter(),
        }
    }

    pub fn to_owned_vec(&self) -> Vec<Option<String>> {
        self.spans
            .iter()
            .map(|sp| sp.slice(self.arena).map(str::to_owned))
            .collect()
    }
}

impl fmt::Debug for RowRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl PartialEq for RowRef<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

impl Eq for RowRef<'_> {}

impl PartialEq<[Option<String>]> for RowRef<'_> {
    fn eq(&self, other: &[Option<String>]) -> bool {
        self.len() == other.len()
            && self
                .iter()
                .zip(other.iter())
                .all(|(a, b)| a == b.as_deref())
    }
}

impl<const N: usize> PartialEq<[Option<String>; N]> for RowRef<'_> {
    fn eq(&self, other: &[Option<String>; N]) -> bool {
        *self == other[..]
    }
}

impl PartialEq<Vec<Option<String>>> for RowRef<'_> {
    fn eq(&self, other: &Vec<Option<String>>) -> bool {
        *self == *other.as_slice()
    }
}

pub struct RowRefIter<'a> {
    arena: &'a str,
    spans: std::slice::Iter<'a, CellSpan>,
}

impl<'a> Iterator for RowRefIter<'a> {
    type Item = Option<&'a str>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.spans.next().map(|sp| sp.slice(self.arena))
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.spans.size_hint()
    }
}

impl ExactSizeIterator for RowRefIter<'_> {}

impl<'a> IntoIterator for RowRef<'a> {
    type Item = Option<&'a str>;
    type IntoIter = RowRefIter<'a>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

pub struct RowStoreIter<'a> {
    store: &'a RowStore,
    idx: usize,
    end: usize,
}

impl<'a> Iterator for RowStoreIter<'a> {
    type Item = RowRef<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.idx >= self.end {
            return None;
        }
        let row = self.store.get(self.idx);
        self.idx += 1;
        row
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let rem = self.end.saturating_sub(self.idx);
        (rem, Some(rem))
    }
}

impl ExactSizeIterator for RowStoreIter<'_> {}

impl DoubleEndedIterator for RowStoreIter<'_> {
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> {
        if self.idx >= self.end {
            return None;
        }
        self.end -= 1;
        self.store.get(self.end)
    }
}

impl<'a> IntoIterator for &'a RowStore {
    type Item = RowRef<'a>;
    type IntoIter = RowStoreIter<'a>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl fmt::Debug for RowStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl PartialEq for RowStore {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

impl Eq for RowStore {}

impl PartialEq<[Vec<Option<String>>]> for RowStore {
    fn eq(&self, other: &[Vec<Option<String>>]) -> bool {
        self.len() == other.len() && self.iter().zip(other.iter()).all(|(a, b)| a == *b)
    }
}

impl<const N: usize> PartialEq<[Vec<Option<String>>; N]> for RowStore {
    fn eq(&self, other: &[Vec<Option<String>>; N]) -> bool {
        *self == other[..]
    }
}

impl PartialEq<Vec<Vec<Option<String>>>> for RowStore {
    fn eq(&self, other: &Vec<Vec<Option<String>>>) -> bool {
        *self == *other.as_slice()
    }
}

impl From<Vec<Vec<Option<String>>>> for RowStore {
    fn from(rows: Vec<Vec<Option<String>>>) -> Self {
        Self::from_vecs(rows)
    }
}

impl FromIterator<Vec<Option<String>>> for RowStore {
    fn from_iter<T: IntoIterator<Item = Vec<Option<String>>>>(iter: T) -> Self {
        let iter = iter.into_iter();
        let (lower, _) = iter.size_hint();
        let mut store = if lower > 0 {
            Self::with_capacity(lower, 8, lower.saturating_mul(64))
        } else {
            Self::new()
        };
        for row in iter {
            store.push_row(row);
        }
        store
    }
}

impl Extend<Vec<Option<String>>> for RowStore {
    fn extend<T: IntoIterator<Item = Vec<Option<String>>>>(&mut self, iter: T) {
        for row in iter {
            self.push_row(row);
        }
    }
}

impl Serialize for RowStore {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        struct RowSerialize<'a>(RowRef<'a>);
        impl Serialize for RowSerialize<'_> {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                let mut seq = serializer.serialize_seq(Some(self.0.len()))?;
                for cell in self.0.iter() {
                    seq.serialize_element(&cell)?;
                }
                seq.end()
            }
        }
        let mut seq = serializer.serialize_seq(Some(self.len()))?;
        for row in self.iter() {
            seq.serialize_element(&RowSerialize(row))?;
        }
        seq.end()
    }
}

impl<'de> Deserialize<'de> for RowStore {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct RowStoreVisitor;
        impl<'de> Visitor<'de> for RowStoreVisitor {
            type Value = RowStore;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a sequence of table rows")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut store = RowStore::new();
                while let Some(row) = seq.next_element::<Vec<Option<String>>>()? {
                    store.push_row(row);
                }
                Ok(store)
            }
        }
        deserializer.deserialize_seq(RowStoreVisitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_nulls_empty_strings_and_unicode() {
        let mut store = RowStore::new();
        assert_eq!(store.estimated_heap_bytes(), 0);
        {
            let mut rb = store.begin_row();
            rb.push_display(42);
            rb.push_null();
            rb.push_str("");
            rb.push_str("你好 VeloDB 🚀");
        }
        store.push_row(vec![
            Some("99".into()),
            Some("ok".into()),
            None,
            Some("tail".into()),
        ]);

        assert_eq!(store.len(), 2);
        assert_eq!(store.cell(0, 0), Some("42"));
        assert_eq!(store.cell_opt(0, 1), Some(None));
        assert_eq!(store.cell(0, 2), Some(""));
        assert_eq!(store.cell(0, 3), Some("你好 VeloDB 🚀"));
        assert_eq!(store.cell_opt(0, 99), None);

        let r0 = store.get(0).unwrap();
        assert_eq!(
            r0,
            [Some("42".into()), None, Some("".into()), Some("你好 VeloDB 🚀".into())]
        );

        let json = serde_json::to_string(&store).unwrap();
        let decoded: RowStore = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, store);
    }

    #[test]
    fn set_cell_truncate_and_extend_store() {
        let mut a = RowStore::from_vecs(vec![
            vec![Some("1".into()), Some("alice".into())],
            vec![Some("2".into()), None],
        ]);
        let rev0 = a.rev();
        assert!(a.set_cell(1, 1, Some("bob")));
        assert!(a.rev() > rev0);
        assert_eq!(a.cell(1, 1), Some("bob"));
        assert!(a.set_cell(0, 1, None));
        assert_eq!(a.cell_opt(0, 1), Some(None));
        assert!(!a.set_cell(0, 5, Some("x")));

        let b = RowStore::from_vecs(vec![vec![Some("3".into()), Some("carol".into())]]);
        a.extend_store(&b);
        assert_eq!(a.len(), 3);
        assert_eq!(a.cell(2, 1), Some("carol"));

        a.truncate(2);
        assert_eq!(a.len(), 2);
        a.truncate(0);
        assert!(a.is_empty());
    }

    #[test]
    fn memory_footprint_is_dramatically_smaller_than_nested_vecs() {
        let rows = 10_000usize;
        let cols = 20usize;
        let mut store = RowStore::with_capacity(rows, cols, rows * cols * 12);
        let mut raw_text_bytes = 0usize;
        for r in 0..rows {
            let mut rb = store.begin_row();
            for c in 0..cols {
                if (r + c) % 5 == 0 {
                    rb.push_null();
                } else {
                    let s = format!("val_{r}_{c}");
                    raw_text_bytes += s.len();
                    rb.push_str(&s);
                }
            }
        }
        store.shrink_to_fit();

        // Nested Vec<Vec<Option<String>>> lower-bound heap overhead:
        // outer Vec (rows * 24) + inner Vecs (rows * cols * 24)
        // + individual String heap allocations (non_null_cells * 32B min malloc bucket)
        let non_null_cells = rows * cols * 4 / 5;
        let nested_est = rows * 24 + rows * cols * 24 + non_null_cells * 32;
        let flat_bytes = store.estimated_heap_bytes();

        assert!(
            flat_bytes < nested_est / 2,
            "RowStore ({flat_bytes} B) should be <50% of nested Vec estimate ({nested_est} B; raw text = {raw_text_bytes} B)"
        );
    }

    #[test]
    fn cache_ptr_is_unique_across_distinct_stores_and_set_cell_guards_overflow() {
        let a = RowStore::from_vecs(vec![vec![Some("1".into()), Some("x".into())]]);
        let key_a = a.cache_ptr();
        drop(a);
        let mut b = RowStore::from_vecs(vec![vec![Some("1".into()), Some("x".into())]]);
        assert_ne!(
            key_a,
            b.cache_ptr(),
            "fresh RowStore must not collide with dropped store's cache_ptr"
        );
        assert!(!b.set_cell(0, usize::MAX, Some("overflow")));
        assert!(!b.set_cell(usize::MAX, 0, Some("overflow")));
        assert_eq!(b.cell(0, 1), Some("x"));
    }
}
