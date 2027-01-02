import assert from 'node:assert/strict';
import { test } from 'node:test';
import { firstRow, libraryRows, nextFile } from '../ui/js/pages/library-layout.js';

test('keeps keyboard navigation across group headings and uneven rows', () => {
  const layout = libraryRows(['A', 'A', 'A', 'B', 'C', 'C'], 2, 100, 30, (name) => name);
  assert.deepEqual(layout.positions, [1, 1, 2, 4, 6, 6]);
  assert.equal(nextFile(layout, 1, 'ArrowDown'), 2);
  assert.equal(nextFile(layout, 2, 'ArrowDown'), 3);
  assert.equal(nextFile(layout, 5, 'ArrowUp'), 3);
  assert.equal(nextFile(layout, 5, 'Home'), 0);
  assert.equal(nextFile(layout, 0, 'End'), 5);
});

test('finds a bounded viewport of rows in a 20,000-file catalog', () => {
  const entries = Array.from({ length: 20000 }, (_, index) => Math.floor(index / 75));
  const layout = libraryRows(entries, 5, 160, 32, (group) => String(group));
  const { rows, height } = layout;
  for (let y = 0; y < height; y += 997) {
    const first = firstRow(rows, y);
    const last = firstRow(rows, y + 1000);
    assert(rows[first].top <= y && y < rows[first].top + rows[first].height);
    assert(last - first < 10);
  }
  assert.equal(firstRow(rows, height), rows.length);
});
