import { CheckCircle2, Download, FileSpreadsheet, Upload } from 'lucide-react';
import { useMemo, useRef, useState } from 'react';
import { post } from '../api';
import { Empty, Field, PageHeader } from '../components/ui';
import { useSession } from '../context';
import { todayIso } from '../format';

type ImportKind = 'items' | 'parties' | 'opening-stock' | 'opening-balances';

interface ColumnSpec {
  key: string;
  label: string;
  type: 'text' | 'number' | 'boolean' | 'date';
  required?: boolean;
}

interface KindSpec {
  label: string;
  hint: string;
  endpoint: string;
  columns: ColumnSpec[];
  template: string;
}

const KINDS: Record<ImportKind, KindSpec> = {
  items: {
    label: 'أصناف',
    hint: 'الكود المكرر بيتم تخطيه، فتقدر تعيد الاستيراد بأمان بعد تصليح الأخطاء',
    endpoint: '/import/items',
    columns: [
      { key: 'sku', label: 'الكود', type: 'text', required: true },
      { key: 'name', label: 'الاسم', type: 'text', required: true },
      { key: 'base_unit', label: 'الوحدة الأساسية', type: 'text', required: true },
      { key: 'selling_price', label: 'سعر البيع', type: 'number' },
      { key: 'barcode', label: 'الباركود', type: 'text' },
      { key: 'tax_rate_percent', label: 'الضريبة %', type: 'number' },
      { key: 'price_includes_tax', label: 'السعر شامل الضريبة (yes/no)', type: 'boolean' },
      { key: 'big_unit', label: 'وحدة كبيرة', type: 'text' },
      { key: 'big_factor', label: 'عامل الوحدة الكبيرة', type: 'number' },
      { key: 'big_price', label: 'سعر الوحدة الكبيرة', type: 'number' },
      { key: 'big_barcode', label: 'باركود الوحدة الكبيرة', type: 'text' },
    ],
    template:
      'sku,name,base_unit,selling_price,barcode,tax_rate_percent,price_includes_tax,big_unit,big_factor,big_price,big_barcode\n' +
      'SUG-1KG,سكر أبيض 1 كجم,قطعة,45,6221001001,14,no,كرتونة,12,510,6221001012\n' +
      'RICE-5KG,أرز مصري 5 كجم,شوال,210,6221002001,14,no,,,,\n',
  },
  parties: {
    label: 'عملاء وموردين',
    hint: 'النوع customer للعميل وsupplier للمورد، والتكرار بالاسم والنوع بيتم تخطيه',
    endpoint: '/import/parties',
    columns: [
      { key: 'kind', label: 'النوع', type: 'text', required: true },
      { key: 'name', label: 'الاسم', type: 'text', required: true },
      { key: 'phone', label: 'التليفون', type: 'text' },
      { key: 'tax_id', label: 'الرقم الضريبي', type: 'text' },
      { key: 'credit_limit', label: 'حد الائتمان', type: 'number' },
    ],
    template:
      'kind,name,phone,tax_id,credit_limit\n' +
      'customer,أحمد محمود,01001234567,,5000\n' +
      'supplier,شركة الأغذية المتحدة,01009876543,123456789,\n',
  },
  'opening-stock': {
    label: 'مخزون افتتاحي',
    hint: 'بيتسجل حركة مخزون وقيد محاسبي مقابل حساب الأرصدة الافتتاحية، وبيندمج في متوسط التكلفة. استورد الأصناف الأول',
    endpoint: '/import/opening-stock',
    columns: [
      { key: 'sku', label: 'كود الصنف', type: 'text', required: true },
      { key: 'quantity', label: 'الكمية بالوحدة الأساسية', type: 'number', required: true },
      { key: 'unit_cost', label: 'تكلفة الوحدة', type: 'number', required: true },
    ],
    template: 'sku,quantity,unit_cost\nSUG-1KG,120,38.5\nRICE-5KG,40,175\n',
  },
  'opening-balances': {
    label: 'أرصدة افتتاحية',
    hint: 'ديون العملاء والموردين من النظام القديم: بتظهر في أعمار الديون وكشف الحساب وقابلة للتحصيل بسندات، من غير ما تدخل في المبيعات أو الضريبة. استورد العملاء والموردين الأول',
    endpoint: '/import/opening-balances',
    columns: [
      { key: 'party_name', label: 'اسم العميل / المورد', type: 'text', required: true },
      { key: 'kind', label: 'النوع', type: 'text', required: true },
      { key: 'amount', label: 'المبلغ المستحق', type: 'number', required: true },
      { key: 'due_date', label: 'تاريخ الاستحقاق', type: 'date' },
    ],
    template:
      'party_name,kind,amount,due_date\n' +
      'أحمد محمود,customer,1250,2026-12-15\n' +
      'شركة الأغذية المتحدة,supplier,8400,2027-01-10\n',
  },
};

/** Minimal CSV parser: quotes, escaped quotes, CRLF, BOM, comma or
 *  semicolon delimiter (Arabic-locale Excel exports semicolons). */
export function parseCsv(text: string): string[][] {
  const clean = text.replace(/^\uFEFF/, '');
  const firstLine = clean.split(/\r?\n/, 1)[0] ?? '';
  const delimiter = (firstLine.match(/;/g)?.length ?? 0) > (firstLine.match(/,/g)?.length ?? 0) ? ';' : ',';
  const rows: string[][] = [];
  let row: string[] = [];
  let field = '';
  let inQuotes = false;
  for (let i = 0; i < clean.length; i++) {
    const char = clean[i];
    if (inQuotes) {
      if (char === '"') {
        if (clean[i + 1] === '"') {
          field += '"';
          i++;
        } else {
          inQuotes = false;
        }
      } else {
        field += char;
      }
    } else if (char === '"') {
      inQuotes = true;
    } else if (char === delimiter) {
      row.push(field);
      field = '';
    } else if (char === '\n' || char === '\r') {
      if (char === '\r' && clean[i + 1] === '\n') i++;
      row.push(field);
      field = '';
      if (row.some((cell) => cell.trim() !== '')) rows.push(row);
      row = [];
    } else {
      field += char;
    }
  }
  row.push(field);
  if (row.some((cell) => cell.trim() !== '')) rows.push(row);
  return rows;
}

interface ImportResult {
  created: number;
  skipped: number;
  errors: Array<{ row: number; message: string }>;
}

export default function ImportPage() {
  const session = useSession();
  const [kind, setKind] = useState<ImportKind>('items');
  const [fileName, setFileName] = useState('');
  const [rows, setRows] = useState<Array<Record<string, string>>>([]);
  const [parseError, setParseError] = useState<string | null>(null);
  const [result, setResult] = useState<ImportResult | null>(null);
  const [busy, setBusy] = useState(false);
  const [businessDate, setBusinessDate] = useState(todayIso());
  const fileRef = useRef<HTMLInputElement>(null);

  const spec = KINDS[kind];
  const canImport = session.me.role === 'owner' || session.me.role === 'admin';

  const payloadRows = useMemo(
    () =>
      rows.map((row) => {
        const payload: Record<string, unknown> = {};
        for (const column of spec.columns) {
          const raw = (row[column.key] ?? '').trim();
          if (raw === '') {
            payload[column.key] = column.required && column.type === 'text' ? '' : null;
          } else if (column.type === 'number') {
            payload[column.key] = raw.replace(/,/g, '');
          } else if (column.type === 'boolean') {
            payload[column.key] = ['yes', 'true', '1', 'نعم'].includes(raw.toLowerCase());
          } else {
            payload[column.key] = raw;
          }
        }
        return payload;
      }),
    [rows, spec],
  );

  async function onFile(file: File) {
    setResult(null);
    setParseError(null);
    setFileName(file.name);
    try {
      const text = await file.text();
      const parsed = parseCsv(text);
      if (parsed.length < 2) {
        setRows([]);
        setParseError('الملف فاضي أو فيه عنوان بس من غير صفوف بيانات');
        return;
      }
      const headers = parsed[0].map((h) => h.trim().toLowerCase());
      const known = spec.columns.map((c) => c.key);
      const useHeaders = headers.some((h) => known.includes(h));
      const dataRows = parsed.slice(1).map((cells) => {
        const record: Record<string, string> = {};
        spec.columns.forEach((column, index) => {
          const cellIndex = useHeaders ? headers.indexOf(column.key) : index;
          record[column.key] = cellIndex >= 0 ? (cells[cellIndex] ?? '') : '';
        });
        return record;
      });
      setRows(dataRows);
    } catch {
      setParseError('مش قادر أقرأ الملف، اتأكد إنه CSV محفوظ من Excel');
    }
  }

  function downloadTemplate() {
    const blob = new Blob(['\uFEFF' + spec.template], { type: 'text/csv;charset=utf-8' });
    const url = URL.createObjectURL(blob);
    const link = document.createElement('a');
    link.href = url;
    link.download = `dokkan-${kind}-template.csv`;
    link.click();
    URL.revokeObjectURL(url);
  }

  async function submit() {
    setBusy(true);
    setResult(null);
    try {
      const body: Record<string, unknown> = { rows: payloadRows };
      if (kind === 'opening-stock') {
        body.warehouse_id = session.warehouseId;
        body.business_date = businessDate;
      }
      if (kind === 'opening-balances') {
        body.branch_id = session.branchId;
        body.warehouse_id = session.warehouseId;
        body.business_date = businessDate;
      }
      const imported = await post<ImportResult>(spec.endpoint, body);
      setResult(imported);
      if (imported.created > 0) {
        session.toast(`اتستورد ${imported.created} صف بنجاح`);
      }
    } catch (error) {
      session.toast(error instanceof Error ? error.message : 'مشكلة في الاستيراد', 'error');
    } finally {
      setBusy(false);
    }
  }

  return (
    <div>
      <PageHeader
        title="الاستيراد والترحيل"
        subtitle="انقل أصنافك وعملاءك وأرصدتك من Excel أو نظامك القديم بملفات CSV"
      />

      {!canImport && (
        <p className="mb-4 rounded-2xl border border-amber-200 bg-amber-50 px-4 py-3 text-sm text-amber-800">
          الاستيراد للمالك والمدير بس، دورك الحالي يقدر يشوف القوالب والمعاينة فقط
        </p>
      )}

      <div className="mb-5 flex flex-wrap gap-1 rounded-2xl bg-stone-200/60 p-1 text-sm font-semibold sm:inline-flex">
        {(Object.entries(KINDS) as Array<[ImportKind, KindSpec]>).map(([value, item]) => (
          <button
            key={value}
            onClick={() => {
              setKind(value);
              setRows([]);
              setFileName('');
              setResult(null);
              setParseError(null);
            }}
            className={`rounded-xl px-4 py-2 transition-colors ${kind === value ? 'bg-white shadow-card' : 'text-stone-500'}`}
          >
            {item.label}
          </button>
        ))}
      </div>

      <section className="card p-5">
        <p className="mb-4 max-w-3xl text-sm leading-relaxed text-stone-500">{spec.hint}</p>

        <div className="flex flex-wrap items-end gap-3">
          <button className="btn-outline" onClick={downloadTemplate}>
            <Download className="h-4 w-4" />
            تحميل قالب {spec.label}
          </button>
          <button className="btn-primary" onClick={() => fileRef.current?.click()}>
            <Upload className="h-4 w-4" />
            اختيار ملف CSV
          </button>
          <input
            ref={fileRef}
            type="file"
            accept=".csv,text/csv"
            className="hidden"
            onChange={(e) => {
              const file = e.target.files?.[0];
              if (file) void onFile(file);
              e.target.value = '';
            }}
          />
          {(kind === 'opening-stock' || kind === 'opening-balances') && (
            <Field label="تاريخ الترحيل">
              <input
                type="date"
                className="input !w-44"
                value={businessDate}
                onChange={(e) => setBusinessDate(e.target.value)}
              />
            </Field>
          )}
          {fileName && (
            <span className="flex items-center gap-2 pb-2 text-sm font-medium text-stone-500">
              <FileSpreadsheet className="h-4 w-4 text-brand-700" />
              {fileName} — {rows.length} صف
            </span>
          )}
        </div>

        <ol className="mt-4 list-decimal space-y-1 ps-5 text-sm text-stone-500">
          <li>حمل القالب واملاه في Excel، أو جهز ملفك بنفس عناوين الأعمدة</li>
          <li>احفظ الملف بصيغة CSV وارفعه هنا وراجع المعاينة</li>
          <li>نفذ الاستيراد: الصف الغلط بيترفض لوحده وباقي الصفوف تكمل</li>
        </ol>

        {parseError && (
          <p className="mt-4 rounded-xl border border-red-200 bg-red-50 px-4 py-3 text-sm font-medium text-brick">
            {parseError}
          </p>
        )}

        {rows.length > 0 && (
          <>
            <div className="mt-5 overflow-x-auto rounded-2xl border border-stone-200">
              <table className="w-full min-w-[720px]">
                <thead className="border-b border-stone-100 bg-stone-50/70">
                  <tr>
                    <th className="th">#</th>
                    {spec.columns.map((column) => (
                      <th key={column.key} className="th">
                        {column.label}
                        {column.required && <span className="text-brick"> *</span>}
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody className="divide-y divide-stone-100">
                  {rows.slice(0, 10).map((row, index) => (
                    <tr key={index}>
                      <td className="td text-stone-400">{index + 1}</td>
                      {spec.columns.map((column) => (
                        <td key={column.key} className="td">
                          {row[column.key] || <span className="text-stone-300">—</span>}
                        </td>
                      ))}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
            {rows.length > 10 && (
              <p className="mt-2 text-[13px] text-stone-400">
                المعاينة لأول 10 صفوف من {rows.length}، والاستيراد هيشمل الكل
              </p>
            )}
            <button
              className="btn-amber mt-4 !px-6 !py-3"
              disabled={busy || !canImport}
              onClick={submit}
            >
              {busy ? 'جاري الاستيراد…' : `استيراد ${rows.length} صف`}
            </button>
          </>
        )}

        {rows.length === 0 && !parseError && (
          <Empty title="لسه مفيش ملف" hint="حمل القالب أو ارفع ملف CSV جاهز عشان تشوف المعاينة هنا" />
        )}

        {result && (
          <div className="mt-5 rounded-2xl border border-brand-100 bg-brand-50 p-4">
            <p className="flex items-center gap-2 font-bold text-brand-900">
              <CheckCircle2 className="h-5 w-5 text-brand-700" />
              اتعمل {result.created}، واتخطى {result.skipped} مكرر، و{result.errors.length} صف فيه مشكلة
            </p>
            {result.errors.length > 0 && (
              <ul className="mt-3 space-y-1.5 text-sm text-brick">
                {result.errors.map((error) => (
                  <li key={error.row}>
                    صف {error.row}: {error.message}
                  </li>
                ))}
              </ul>
            )}
            {result.errors.length > 0 && (
              <p className="mt-3 text-sm text-stone-500">
                صلح الصفوف دي في الملف وارفعه تاني، اللي اتستورد قبل كده هيتم تخطيه كمكرر
              </p>
            )}
          </div>
        )}
      </section>
    </div>
  );
}
