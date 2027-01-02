// Pure layout for the Library's virtual grid. Group headers are rows too,
// so even a folder view with thousands of headings has a bounded DOM.

export function libraryRows(files, columns, rowHeight, headingHeight, groupBy) {
  const rows = [];
  const positions = [];
  let top = 0;
  for (let start = 0; start < files.length;) {
    const label = groupBy(files[start]);
    let end = start + 1;
    while (end < files.length && groupBy(files[end]) === label) end++;
    rows.push({ label, top, height: headingHeight });
    top += headingHeight;
    while (start < end) {
      const count = Math.min(columns, end - start);
      for (let i = 0; i < count; i++) positions[start + i] = rows.length;
      rows.push({ start, count, top, height: rowHeight });
      top += rowHeight;
      start += count;
    }
  }
  return { rows, positions, height: top };
}

export function firstRow(rows, y) {
  let lo = 0;
  let hi = rows.length;
  while (lo < hi) {
    const mid = Math.floor((lo + hi) / 2);
    if (rows[mid].top + rows[mid].height <= y) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

export function nextFile(layout, index, key) {
  if (key === 'Home') return 0;
  if (key === 'End') return layout.positions.length - 1;
  if (key === 'ArrowLeft') return Math.max(0, index - 1);
  if (key === 'ArrowRight') return Math.min(layout.positions.length - 1, index + 1);
  if (key !== 'ArrowUp' && key !== 'ArrowDown') return null;
  const row = layout.positions[index];
  const direction = key === 'ArrowUp' ? -1 : 1;
  const column = index - layout.rows[row].start;
  for (let target = row + direction; target >= 0 && target < layout.rows.length; target += direction) {
    const next = layout.rows[target];
    if (next.count) return next.start + Math.min(column, next.count - 1);
  }
  return index;
}
