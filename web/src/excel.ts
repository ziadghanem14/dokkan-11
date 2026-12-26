/** Excel export/import via SheetJS, loaded on demand so the till
 *  bundle stays light until someone actually uses it. */
export async function exportExcel(
  filename: string,
  sheetName: string,
  rows: Array<Record<string, string | number>>,
): Promise<void> {
  const XLSX = await import('xlsx');
  const sheet = XLSX.utils.json_to_sheet(rows);
  const book = XLSX.utils.book_new();
  XLSX.utils.book_append_sheet(book, sheet, sheetName);
  XLSX.writeFile(book, filename);
}

export async function readExcelRows(file: File): Promise<string[][]> {
  const XLSX = await import('xlsx');
  const buffer = await file.arrayBuffer();
  const book = XLSX.read(buffer, { type: 'array' });
  const sheet = book.Sheets[book.SheetNames[0]];
  const rows = XLSX.utils.sheet_to_json<unknown[]>(sheet, {
    header: 1,
    raw: false,
    defval: '',
  });
  return rows
    .map((row) => row.map((cell) => String(cell ?? '')))
    .filter((row) => row.some((cell) => cell.trim() !== ''));
}
