//! Streams rows into an RVTools-layout xlsx workbook (and optional CSV files).

use crate::cell::Cell;
use crate::schema::{self, Dynamic, Sheet, ALL};
use anyhow::{anyhow, Context, Result};
use rust_xlsxwriter::{DocProperties, Format, Workbook};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

const MAX_ROWS: u32 = 1_048_575; // data rows below the header

pub struct Book {
    wb: Option<Workbook>,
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
}

impl Book {
    pub fn create(xlsx_path: &Path, csv_dir: Option<&Path>, tmpdir: &Path, dynamic: &Dynamic, write_xlsx: bool) -> Result<Book> {
        let headers: Vec<Vec<String>> = ALL.iter().map(|s| schema::headers(*s, dynamic)).collect();
        let date_cols: Vec<Vec<bool>> = ALL
            .iter()
            .zip(headers.iter())
            .map(|(s, hs)| hs.iter().map(|h| schema::is_date_column(*s, h)).collect())
            .collect();
        let fmt_header = Format::new().set_bold();
        let fmt_date = Format::new().set_num_format("yyyy/mm/dd hh:mm:ss");
        let mut wb = None;
        if write_xlsx {
            let mut w = Workbook::new();
            w.set_tempdir(tmpdir).context("cannot use the output directory for temporary files")?;
            let props = DocProperties::new()
                .set_author("RVTools")
                .set_comment(concat!(
                    "Produced by VEAT Collector ",
                    env!("CARGO_PKG_VERSION"),
                    " in the RVTools 4.8.2 workbook layout"
                ))
                .set_company("");
            w.set_properties(&props);
            for (i, s) in ALL.iter().enumerate() {
                let ws = w.add_worksheet_with_low_memory();
                ws.set_name(s.name())?;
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
            for (i, s) in ALL.iter().enumerate() {
                let f = File::create(tmp.join(schema::csv_name(*s)))?;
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
            csv,
            next_row: vec![1; ALL.len()],
            widths,
            truncated: vec![false; ALL.len()],
            headers,
            date_cols,
            fmt_header,
            fmt_date,
            csv_dir: csv_dirs,
            finished: false,
            xlsx_path: xlsx_path.to_path_buf(),
            tmp_path,
        })
    }

    pub fn row(&mut self, sheet: Sheet, cells: &[Cell]) -> Result<()> {
        let si = sheet.idx();
        let ncols = self.headers[si].len();
        if cells.len() != ncols {
            return Err(anyhow!("internal: {} row has {} cells for {} columns", sheet.name(), cells.len(), ncols));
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

    pub fn truncated_sheets(&self) -> Vec<&'static str> {
        ALL.iter().zip(&self.truncated).filter(|(_, t)| **t).map(|(s, _)| s.name()).collect()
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
        for (si, _) in ALL.iter().enumerate() {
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
