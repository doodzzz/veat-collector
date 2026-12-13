//! Streams rows into the xlsx export workbook (and optional CSV files).

use crate::cell::Cell;
use crate::schema::{self, Dynamic, Sheet, ALL};
use anyhow::{anyhow, Context, Result};
use rust_xlsxwriter::{DocProperties, Format, Workbook};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

const MAX_ROWS: u32 = 1_048_575; // data rows below the header

/// One worksheet of a workbook layout: name, column headers and which columns hold dates.
pub struct SheetDef {
    pub name: String,
    pub headers: Vec<String>,
    pub dates: Vec<bool>,
}

pub struct Book {
    wb: Option<Workbook>,
    names: Vec<String>,
    csv: Vec<csv::Writer<BufWriter<File>>>,
    pub headers: Vec<Vec<String>>,
    date_cols: Vec<Vec<bool>>,
    next_row: Vec<u32>,
    widths: Vec<Vec<usize>>,
    truncated: Vec<bool>,
    fmt_header: Format,
    fmt_date: Format,
    xlsx_path: PathBuf,
    tmp_path: PathBuf,
    /// CSV files are written into `<csv_dir>.partial` and renamed when complete.
    csv_dir: Option<(PathBuf, PathBuf)>,
    finished: bool,
    /// Sheets inserted into the vCenter layout (the deeper configuration sheets before vHealth):
    /// fixed sheets from `shift_from` on move `shift` places to the right.
    shift_from: usize,
    shift: usize,
}

impl Book {
    /// The vCenter workbook (`schema::ALL`).
    #[allow(dead_code)]
    pub fn create(xlsx_path: &Path, csv_dir: Option<&Path>, tmpdir: &Path, dynamic: &Dynamic, write_xlsx: bool) -> Result<Book> {
        Book::create_with(xlsx_path, csv_dir, tmpdir, dynamic, write_xlsx, Vec::new())
    }

    /// The vCenter workbook with `extra` sheets before vHealth; returns the book and the index
    /// of the first extra sheet (for `row_at`).
    pub fn create_with(xlsx_path: &Path, csv_dir: Option<&Path>, tmpdir: &Path, dynamic: &Dynamic, write_xlsx: bool, extra: Vec<SheetDef>) -> Result<Book> {
        let mut defs: Vec<SheetDef> = ALL
            .iter()
            .map(|s| {
                let headers = schema::headers(*s, dynamic);
                let dates = headers.iter().map(|h| schema::is_date_column(*s, h)).collect();
                SheetDef { name: s.name().to_string(), headers, dates }
            })
            .collect();
        let at = Sheet::VHealth.idx();
        let shift = extra.len();
        defs.splice(at..at, extra);
        let mut b = Book::create_defs(xlsx_path, csv_dir, tmpdir, defs, write_xlsx)?;
        b.shift_from = at;
        b.shift = shift;
        Ok(b)
    }

    /// Index of the first sheet inserted by `create_with`.
    pub fn extra_at(&self) -> usize {
        self.shift_from
    }

    /// A workbook with the given sheets (the Cloud Director workbook).
    pub fn create_defs(xlsx_path: &Path, csv_dir: Option<&Path>, tmpdir: &Path, defs: Vec<SheetDef>, write_xlsx: bool) -> Result<Book> {
        let names: Vec<String> = defs.iter().map(|d| d.name.clone()).collect();
        let n = defs.len();
        let (headers, date_cols): (Vec<Vec<String>>, Vec<Vec<bool>>) = defs.into_iter().map(|d| (d.headers, d.dates)).unzip();
        let fmt_header = Format::new().set_bold();
        let fmt_date = Format::new().set_num_format("yyyy/mm/dd hh:mm:ss");
        let mut wb = None;
        if write_xlsx {
            let mut w = Workbook::new();
            w.set_tempdir(tmpdir).context("cannot use the output directory for temporary files")?;
            let props = DocProperties::new()
                .set_author(schema::PRODUCT)
                .set_comment(concat!("Produced by VEAT-Collector ", env!("CARGO_PKG_VERSION")))
                .set_company("");
            w.set_properties(&props);
            for (i, name) in names.iter().enumerate() {
                let ws = w.add_worksheet_with_low_memory();
                ws.set_name(name)?;
                for (c, h) in headers[i].iter().enumerate() {
                    ws.write_string_with_format(0, c as u16, h, &fmt_header)?;
                }
            }
            wb = Some(w);
        }
        let mut csv = Vec::new();
        let mut csv_dirs = None;
        if let Some(dir) = csv_dir {
            let mut tmp = dir.as_os_str().to_owned();
            tmp.push(".partial");
            let tmp = PathBuf::from(tmp);
            let _ = std::fs::remove_dir_all(&tmp);
            std::fs::create_dir_all(&tmp).with_context(|| format!("cannot create {}", tmp.display()))?;
            for (i, name) in names.iter().enumerate() {
                let f = File::create(tmp.join(format!("{}_tab{name}.csv", schema::PRODUCT)))?;
                let mut w = csv::WriterBuilder::new().quote_style(csv::QuoteStyle::Necessary).from_writer(BufWriter::new(f));
                w.write_record(&headers[i])?;
                csv.push(w);
            }
            csv_dirs = Some((tmp, dir.to_path_buf()));
        }
        let widths = headers.iter().map(|hs| hs.iter().map(|h| h.chars().count()).collect()).collect();
        let tmp_path = xlsx_path.with_extension("xlsx.partial");
        Ok(Book {
            wb,
            names,
            csv,
            next_row: vec![1; n],
            widths,
            truncated: vec![false; n],
            headers,
            date_cols,
            fmt_header,
            fmt_date,
            csv_dir: csv_dirs,
            finished: false,
            xlsx_path: xlsx_path.to_path_buf(),
            tmp_path,
            shift_from: usize::MAX,
            shift: 0,
        })
    }

    pub fn row(&mut self, sheet: Sheet, cells: &[Cell]) -> Result<()> {
        let i = sheet.idx();
        self.row_at(if i >= self.shift_from { i + self.shift } else { i }, cells)
    }

    /// A row of the `si`-th sheet of the layout.
    pub fn row_at(&mut self, si: usize, cells: &[Cell]) -> Result<()> {
        let ncols = self.headers[si].len();
        if cells.len() != ncols {
            return Err(anyhow!("internal: {} row has {} cells for {} columns", self.names[si], cells.len(), ncols));
        }
        if let Some(w) = self.csv.get_mut(si) {
            let rec: Vec<String> = cells.iter().map(|c| c.to_csv()).collect();
            w.write_record(&rec)?;
        }
        let r = self.next_row[si];
        if r > MAX_ROWS {
            self.truncated[si] = true;
            return Ok(());
        }
        self.next_row[si] += 1;
        for (c, cell) in cells.iter().enumerate() {
            let l = cell.display_len();
            if l > self.widths[si][c] {
                self.widths[si][c] = l;
            }
        }
        if let Some(wb) = self.wb.as_mut() {
            let ws = wb.worksheet_from_index(si)?;
            for (c, cell) in cells.iter().enumerate() {
                let c16 = c as u16;
                match cell {
                    Cell::E => {}
                    Cell::S(s) => {
                        // Excel caps a cell at 32,767 characters.
                        if s.chars().count() > 32_767 {
                            let t: String = s.chars().take(32_767).collect();
                            ws.write_string(r, c16, &t)?;
                        } else {
                            ws.write_string(r, c16, s)?;
                        }
                    }
                    Cell::I(i) => {
                        ws.write_number(r, c16, *i as f64)?;
                    }
                    Cell::F(f) => {
                        ws.write_number(r, c16, *f)?;
                    }
                    Cell::B(b) => {
                        ws.write_boolean(r, c16, *b)?;
                    }
                    Cell::D(d) => {
                        if self.date_cols[si][c] {
                            ws.write_datetime_with_format(r, c16, d, &self.fmt_date)?;
                        } else {
                            ws.write_string(r, c16, d.format("%Y/%m/%d %H:%M:%S").to_string())?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub fn truncated_sheets(&self) -> Vec<String> {
        self.names.iter().zip(&self.truncated).filter(|(_, t)| **t).map(|(s, _)| s.clone()).collect()
    }

    /// Finish and save. Returns (xlsx path if written).
    pub fn finish(mut self) -> Result<Option<PathBuf>> {
        for w in self.csv.iter_mut() {
            w.flush()?;
        }
        self.csv.clear();
        if let Some((tmp, dir)) = &self.csv_dir {
            let _ = std::fs::remove_dir_all(dir);
            std::fs::rename(tmp, dir).with_context(|| format!("cannot rename {} to {}", tmp.display(), dir.display()))?;
        }
        self.finished = true;
        let Some(mut wb) = self.wb.take() else { return Ok(None) };
        for si in 0..self.names.len() {
            let ws = wb.worksheet_from_index(si)?;
            let ncols = self.headers[si].len() as u16;
            let last = (self.next_row[si] - 1).max(1);
            if ncols > 0 {
                ws.autofilter(0, 0, last, ncols - 1)?;
            }
            ws.set_freeze_panes(1, 1)?;
            for (c, w) in self.widths[si].iter().enumerate() {
                let w = (*w as f64 + 2.0).clamp(8.0, 60.0);
                ws.set_column_width(c as u16, w)?;
            }
        }
        let _ = &self.fmt_header;
        wb.save(&self.tmp_path).with_context(|| format!("cannot write {}", self.tmp_path.display()))?;
        std::fs::rename(&self.tmp_path, &self.xlsx_path)?;
        Ok(Some(self.xlsx_path.clone()))
    }
}

impl Drop for Book {
    /// A collection that failed or was cancelled leaves no half-written files behind.
    fn drop(&mut self) {
        if !self.finished
            && let Some((tmp, _)) = &self.csv_dir
        {
            self.csv.clear();
            let _ = std::fs::remove_dir_all(tmp);
        }
        let _ = std::fs::remove_file(&self.tmp_path);
    }
}
