pub struct Month {
    pub title: String,
    pub first: i32,
    pub days: i32,
    pub today: Option<i32>,
}

impl Month {
    pub fn current(offset: i32) -> Option<Self> {
        let mut local = unsafe { std::mem::zeroed() };
        let time = unsafe { libc::time(std::ptr::null_mut()) };
        if unsafe { libc::localtime_r(&time, &mut local) }.is_null() {
            return None;
        }
        let mut month = Self::new(local.tm_year + 1900, local.tm_mon + offset)?;
        month.today = (offset == 0).then_some(local.tm_mday);
        Some(month)
    }

    fn new(year: i32, month: i32) -> Option<Self> {
        // Normalize at local noon so DST changes near midnight do not shift the date.
        let mut date: libc::tm = unsafe { std::mem::zeroed() };
        date.tm_year = year - 1900;
        date.tm_mon = month;
        date.tm_mday = 1;
        date.tm_hour = 12;
        date.tm_isdst = -1;
        if unsafe { libc::mktime(&mut date) } == -1 { return None; }
        let first = (date.tm_wday + 6) % 7;
        let mut title = [0; 128];
        let len = unsafe { libc::strftime(title.as_mut_ptr(), title.len(), c"%B %Y".as_ptr(), &date) };
        if len == 0 { return None; }
        let title = unsafe { std::ffi::CStr::from_ptr(title.as_ptr()) }.to_string_lossy().into_owned();
        date.tm_mon += 1;
        date.tm_mday = 0;
        date.tm_isdst = -1;
        if unsafe { libc::mktime(&mut date) } == -1 { return None; }
        Some(Self { title, first, days: date.tm_mday, today: None })
    }
}

#[test]
fn month_grid_normalizes_leap_days_and_year_boundaries() {
    let feb = Month::new(2024, 1).unwrap();
    assert_eq!((feb.first, feb.days), (3, 29));
    assert_eq!(Month::new(2025, 1).unwrap().days, 28);
    let january = Month::new(2023, 12).unwrap();
    assert_eq!((january.first, january.days), (0, 31));
    assert_eq!(Month::new(2024, -1).unwrap().days, 31);
}
