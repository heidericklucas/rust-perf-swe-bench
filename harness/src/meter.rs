use std::cell::Cell;

thread_local! {
    static COUNT: Cell<u64> = const { Cell::new(0) };
    static ARMED: Cell<bool> = const { Cell::new(false) };
}

pub fn reset() {
    COUNT.with(|c| c.set(0));
    ARMED.with(|a| a.set(false));
}
pub fn arm() {
    ARMED.with(|a| a.set(true));
}
pub fn disarm() {
    ARMED.with(|a| a.set(false));
}
pub fn count() -> u64 {
    COUNT.with(|c| c.get())
}

#[inline]
pub fn bump(n: u64) {
    if ARMED.with(|a| a.get()) {
        COUNT.with(|c| c.set(c.get() + n));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counts_only_while_armed_and_reset_disarms() {
        reset();
        bump(3); // not armed
        assert_eq!(count(), 0);
        arm();
        bump(2);
        bump(5);
        disarm();
        bump(100); // disarmed
        assert_eq!(count(), 7);
        arm();
        bump(1);
        reset(); // reset must also disarm
        bump(50); // must be ignored (disarmed by reset)
        assert_eq!(count(), 0);
    }
}
