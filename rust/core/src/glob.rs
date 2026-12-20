//! Tiny `fnmatch` (`*` and `?` only) for protected-package and reboot-package patterns.

pub fn fnmatch(pattern: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pattern.chars().collect(), text.chars().collect());
    let (mut pi, mut ti, mut star, mut mark) = (0, 0, None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::fnmatch;

    #[test]
    fn matches_shell_globs() {
        assert!(fnmatch("kernel-*", "kernel-core"));
        assert!(fnmatch("kernel", "kernel") && !fnmatch("kernel", "kernel-core"));
        assert!(fnmatch("*-firmware", "amd-gpu-firmware"));
        assert!(fnmatch("linux-firmware*", "linux-firmware"));
        assert!(fnmatch("mesa-*", "mesa-dri-drivers") && !fnmatch("mesa-*", "libmesa"));
        assert!(fnmatch("a?c", "abc") && !fnmatch("a?c", "ac"));
        assert!(fnmatch("*", "") && fnmatch("", "") && !fnmatch("", "x"));
    }
}
