//! Bitflags tracking which table aspects changed across mutations.

use core::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign};

/// Bitflags indicating which table aspects were mutated.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TableDirtyFlags(u16);

impl TableDirtyFlags {
    /// No aspects changed.
    pub const NONE: Self = Self(0);
    /// Underlying row data changed.
    pub const DATA: Self = Self(1 << 0);
    /// Column definitions changed.
    pub const COLUMNS: Self = Self(1 << 1);
    /// Column or global filter state changed.
    pub const FILTERING: Self = Self(1 << 2);
    /// Sorting state changed.
    pub const SORTING: Self = Self(1 << 3);
    /// Pagination state changed.
    pub const PAGINATION: Self = Self(1 << 4);
    /// Row selection state changed.
    pub const SELECTION: Self = Self(1 << 5);
    /// Column visibility state changed.
    pub const VISIBILITY: Self = Self(1 << 6);
    /// All tracked aspects changed.
    pub const ALL: Self = Self(
        Self::DATA.0
            | Self::COLUMNS.0
            | Self::FILTERING.0
            | Self::SORTING.0
            | Self::PAGINATION.0
            | Self::SELECTION.0
            | Self::VISIBILITY.0,
    );

    /// Returns the raw underlying bit representation.
    #[inline]
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// Returns `true` if no flags are set.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` if all bits in `other` are set in `self`.
    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns `true` if any bit in `other` is set in `self`.
    #[inline]
    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    /// Returns the bitwise union of `self` and `other`.
    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Sets all bits from `other` into `self`.
    #[inline]
    pub const fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }
}

impl BitOr for TableDirtyFlags {
    type Output = Self;

    #[inline]
    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for TableDirtyFlags {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitAnd for TableDirtyFlags {
    type Output = Self;

    #[inline]
    fn bitand(self, rhs: Self) -> Self::Output {
        Self(self.0 & rhs.0)
    }
}

impl BitAndAssign for TableDirtyFlags {
    #[inline]
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}
