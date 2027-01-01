//! Which handler a method picks. This is `../method.rt` without its contracts, for cargo.

/// The place of the handler for a request's method, whose own place is `method`. `has` says which places have a handler.
/// A `HEAD` goes to `GET`'s if there is none for it. With `None` the fallback answers, which is `405` if nobody chose one.
pub fn choose(has: &[bool], method: Option<usize>, get: usize, head: usize) -> Option<usize> {
    let own = method?;
    if own < has.len() && has[own] {
        return Some(own);
    }
    if own == head && get < has.len() && has[get] {
        return Some(get);
    }
    None
}
