//! intellij-rust's `RsMoveFileTest`, `RsMoveFileVisibilityTest`,
//! `RsMoveMultipleFilesTest` and `RsMoveFileReexportTest` (MIT; see
//! `../LICENSE-intellij-rust`), ported: the same fixtures before and after,
//! the fixture folders (`src/test/resources/org/rust/ide/refactoring/move/
//! fixtures/`) as lists of files. Modified: Kotlin to Rust.

mod move_file {
    use super::super::harness::*;

    #[test]
    fn rename_inside_references() {
        check_directory(
            "mod1/foo.rs",
            "mod2",
            &[
                (
                    "main.rs",
                    r#"mod mod1;
mod mod2;

mod usages1 {
    fn test() {
        crate::mod1::foo::func();
        crate::mod1::foo::func2();
    }
}

mod usages2 {
    fn test() {
        use crate::mod1::foo::func;
        func();
    }
}

mod usages3 {
    fn test() {
        use crate::mod1::foo;
        foo::func();
        foo::func2();
    }
}

mod usages4 {
    fn test() {
        use crate::mod1;
        mod1::foo::func();
    }
}

mod usages5 {
    fn test() {
        use crate::mod1::foo::*;
        func();
        func2();
    }
}

mod usages6 {
    // can't change to `use crate::mod2;` because we already have `mod2` in scope
    use crate::mod1;

    mod mod2 {}

    fn test() {
        mod1::foo::func();
    }
}
"#,
                ),
                (
                    "mod1/foo.rs",
                    r#"pub fn func() {}
pub fn func2() {}
"#,
                ),
                (
                    "mod1/mod.rs",
                    r#"pub mod foo;
"#,
                ),
                ("mod2/mod.rs", r#""#),
            ],
            &[
                (
                    "main.rs",
                    r#"mod mod1;
mod mod2;

mod usages1 {
    fn test() {
        crate::mod2::foo::func();
        crate::mod2::foo::func2();
    }
}

mod usages2 {
    fn test() {
        use crate::mod2::foo::func;
        func();
    }
}

mod usages3 {
    fn test() {
        use crate::mod2::foo;
        foo::func();
        foo::func2();
    }
}

mod usages4 {
    fn test() {
        use crate::{mod1, mod2};
        mod2::foo::func();
    }
}

mod usages5 {
    fn test() {
        use crate::mod2::foo::*;
        func();
        func2();
    }
}

mod usages6 {
    // can't change to `use crate::mod2;` because we already have `mod2` in scope
    use crate::mod1;

    mod mod2 {}

    fn test() {
        crate::mod2::foo::func();
    }
}
"#,
                ),
                (
                    "mod1/mod.rs",
                    r#"
"#,
                ),
                (
                    "mod2/foo.rs",
                    r#"pub fn func() {}
pub fn func2() {}
"#,
                ),
                (
                    "mod2/mod.rs",
                    r#"pub mod foo;
"#,
                ),
            ],
        );
    }

    #[test]
    fn rename_outside_references() {
        check_directory(
            "mod1/mod1_inner/foo.rs",
            "mod2",
            &[
                (
                    "main.rs",
                    r#"mod mod1;
mod mod2;
"#,
                ),
                (
                    "mod1/mod.rs",
                    r#"pub mod mod1_inner;

pub fn mod1_func() {}
"#,
                ),
                (
                    "mod1/mod1_inner/foo.rs",
                    r#"fn func() {}

fn test1() {
    use super::mod1_inner_func;
    mod1_inner_func();

    use super::super::mod1_func;
    mod1_func();
}

fn test2() {
    use super::*;
    mod1_inner_func();

    use super::super::*;
    mod1_func();
}

fn test3() {
    foo_inner1::foo_inner1_func();
    foo_inner1::foo_inner2::foo_inner2_func();
}

mod foo_inner1 {
    pub fn foo_inner1_func() {}

    fn test1() {
        super::func();
        foo_inner2::foo_inner2_func();
    }

    fn test2() {
        super::super::mod1_inner_func();
        super::super::super::mod1_func();
    }

    pub mod foo_inner2 {
        pub fn foo_inner2_func() {}

        fn test1() {
            super::super::func();
            super::foo_inner1_func();
        }

        fn test2() {
            super::super::super::mod1_inner_func();
            super::super::super::super::mod1_func();
        }
    }
}
"#,
                ),
                (
                    "mod1/mod1_inner/mod.rs",
                    r#"pub mod foo;

pub fn mod1_inner_func() {}
"#,
                ),
                ("mod2/mod.rs", r#""#),
            ],
            &[
                (
                    "main.rs",
                    r#"mod mod1;
mod mod2;
"#,
                ),
                (
                    "mod1/mod.rs",
                    r#"pub mod mod1_inner;

pub fn mod1_func() {}
"#,
                ),
                (
                    "mod1/mod1_inner/mod.rs",
                    r#"pub fn mod1_inner_func() {}
"#,
                ),
                (
                    "mod2/foo.rs",
                    r#"fn func() {}

fn test1() {
    use crate::mod1::mod1_inner::mod1_inner_func;
    mod1_inner_func();

    use crate::mod1::mod1_func;
    mod1_func();
}

fn test2() {
    use crate::mod1::mod1_inner::*;
    mod1_inner_func();

    use crate::mod1::*;
    mod1_func();
}

fn test3() {
    foo_inner1::foo_inner1_func();
    foo_inner1::foo_inner2::foo_inner2_func();
}

mod foo_inner1 {
    use crate::mod1;
    use crate::mod1::mod1_inner;

    pub fn foo_inner1_func() {}

    fn test1() {
        super::func();
        foo_inner2::foo_inner2_func();
    }

    fn test2() {
        mod1_inner::mod1_inner_func();
        mod1::mod1_func();
    }

    pub mod foo_inner2 {
        use crate::mod1;
        use crate::mod1::mod1_inner;

        pub fn foo_inner2_func() {}

        fn test1() {
            super::super::func();
            super::foo_inner1_func();
        }

        fn test2() {
            mod1_inner::mod1_inner_func();
            mod1::mod1_func();
        }
    }
}
"#,
                ),
                (
                    "mod2/mod.rs",
                    r#"pub mod foo;
"#,
                ),
            ],
        );
    }

    #[test]
    fn simple() {
        check(
            &["mod1/foo.rs"],
            "mod2",
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        mod foo;
    //- mod2.rs
    //- mod1/foo.rs
        pub fn func() {}
    "#,
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
    //- mod2.rs
        mod foo;
    //- mod2/foo.rs
        pub fn func() {}
    "#,
        );
    }

    #[test]
    fn parent_modules_are_declared_inline() {
        check(
            &["mod1/mod1_inner/foo.rs"],
            "mod2/mod2_inner",
            r#"
    //- main.rs
        mod mod1 {
            mod mod1_inner {
                mod foo;
            }
        }
        mod mod2 {
            mod mod2_inner {}
        }
    //- mod1/mod1_inner/.gitkeep
    //- mod1/mod1_inner/foo.rs
        pub fn func() {}
    "#,
            r#"
    //- main.rs
        mod mod1 {
            mod mod1_inner {}
        }
        mod mod2 {
            mod mod2_inner { mod foo; }
        }
    //- mod1/mod1_inner/.gitkeep
    //- mod2/mod2_inner/foo.rs
        pub fn func() {}
    "#,
        );
    }

    #[test]
    fn move_mod_declaration() {
        check(
            &["mod1/foo.rs"],
            "mod2",
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        /// example comment
        #[example_attr]
        pub mod foo;
    //- mod2.rs
    //- mod1/foo.rs
        pub fn func() {}
    "#,
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
    //- mod2.rs
        /// example comment
        #[example_attr]
        pub mod foo;
    //- mod2/foo.rs
        pub fn func() {}
    "#,
        );
    }

    #[test]
    fn target_directory_does_not_exist() {
        check(
            &["mod1/foo.rs"],
            "mod2",
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        mod foo;
    //- mod2.rs
    //- mod1/foo.rs
        pub fn func() {}
    "#,
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
    //- mod2.rs
        mod foo;
    //- mod2/foo.rs
        pub fn func() {}
    "#,
        );
    }

    #[test]
    fn move_to_root_directory() {
        check(
            &["mod1/foo.rs"],
            ".",
            r#"
    //- main.rs
        mod mod1;
    //- mod1/mod.rs
        mod foo;
    //- mod1/foo.rs
        pub fn func() {}
    "#,
            r#"
    //- main.rs
        mod mod1;
        mod foo;
    //- mod1/mod.rs
    //- foo.rs
        pub fn func() {}
    "#,
        );
    }

    #[test]
    fn usages_in_other_crates() {
        check(
            &["mod1/foo.rs"],
            "mod2",
            r#"
    //- main.rs
        extern crate test_package;
        fn test1() {
            use test_package::mod1::foo::func;
            func();
        }
        fn test2() {
            use test_package::mod1;
            mod1::foo::func();
            mod1::foo::func();
            mod1::foo::func();
        }
    //- lib.rs
        pub mod mod1;
        pub mod mod2;
    //- mod1/mod.rs
        pub mod foo;
    //- mod2/mod.rs
    //- mod1/foo.rs
        pub fn func() {}
    "#,
            r#"
    //- main.rs
        extern crate test_package;
        fn test1() {
            use test_package::mod2::foo::func;
            func();
        }
        fn test2() {
            use test_package::{mod1, mod2};
            mod2::foo::func();
            mod2::foo::func();
            mod2::foo::func();
        }
    //- lib.rs
        pub mod mod1;
        pub mod mod2;
    //- mod1/mod.rs
    //- mod2/mod.rs
        pub mod foo;
    //- mod2/foo.rs
        pub fn func() {}
    "#,
        );
    }

    #[test]
    fn use_relative_path_for_inside_references_from_parent_mods() {
        check(
            &["mod1/foo.rs"],
            "inner/mod2",
            r#"
    //- main.rs
        mod mod1;
        mod inner;
    //- mod1/mod.rs
        pub mod foo;
    //- inner/mod.rs
        use crate::mod1::foo::func;
        mod mod2;
    //- inner/mod2/mod.rs
        use crate::mod1::foo::func;
    //- mod1/foo.rs
        use self::foo_inner::foo_inner_func;
        mod foo_inner {
            use super::func;
            pub fn foo_inner_func() {}
        }
        pub fn func() {}
    "#,
            r#"
    //- main.rs
        mod mod1;
        mod inner;
    //- mod1/mod.rs
    //- inner/mod.rs
        use mod2::foo::func;
        mod mod2;
    //- inner/mod2/mod.rs
        use foo::func;

        pub mod foo;
    //- inner/mod2/foo.rs
        use self::foo_inner::foo_inner_func;
        mod foo_inner {
            use super::func;
            pub fn foo_inner_func() {}
        }
        pub fn func() {}
    "#,
        );
    }

    #[test]
    fn add_self_prefix_for_paths_if_exists_crate_with_same_name() {
        check(
            &["mod1/foo.rs"],
            "inner/test_package/mod2",
            r#"
    //- main.rs
        extern crate test_package;
        mod mod1;
        mod inner {
            mod test_package {
                pub mod mod2;
            }
            use crate::mod1::foo;
        }
    //- lib.rs
    //- mod1/mod.rs
        pub mod foo;
    //- inner/test_package/mod2/mod.rs
    //- mod1/foo.rs
        pub fn func() {}
    "#,
            r#"
    //- main.rs
        extern crate test_package;
        mod mod1;
        mod inner {
            mod test_package {
                pub mod mod2;
            }
            use self::test_package::mod2::foo;
        }
    //- lib.rs
    //- mod1/mod.rs
    //- inner/test_package/mod2/mod.rs
        pub mod foo;
    //- inner/test_package/mod2/foo.rs
        pub fn func() {}
    "#,
        );
    }

    // test that we don't use `RsPath::text`, by adding comment containing :: inside `RsPath`
    // we keep existing reference style, so if we erroneously used `RsPath::text`,
    // then this comment will trigger replacing reference to `crate::mod2::foo` (and not to `mod2::foo`)
    #[test]
    fn ignore_comments_inside_rspath() {
        check(
            &["mod1/foo.rs"],
            "mod2",
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
        mod usage {
            fn test() {
                use crate::mod1;
                mod1::/*::*/foo::func();
            }
        }
    //- mod1/mod.rs
        pub mod foo;
    //- mod2.rs
    //- mod1/foo.rs
        pub fn func() {}
    "#,
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
        mod usage {
            fn test() {
                use crate::{mod1, mod2};
                mod2::foo::func();
            }
        }
    //- mod1/mod.rs
    //- mod2.rs
        pub mod foo;
    //- mod2/foo.rs
        pub fn func() {}
    "#,
        );
    }

    #[test]
    fn don_t_search_for_references() {
        check_no_search(
            &["mod1/foo.rs"],
            "mod2",
            r#"
    //- main.rs
        mod mod1;
        mod mod2;

        fn main() {
            mod1::foo::func();
        }
    //- mod1/mod.rs
        mod foo;
    //- mod2/mod.rs
    //- mod1/foo.rs
        pub fn func() {}
    "#,
            r#"
    //- main.rs
        mod mod1;
        mod mod2;

        fn main() {
            mod1::foo::func();
        }
    //- mod1/mod.rs
        mod foo;
    //- mod2/mod.rs
    //- mod2/foo.rs
        pub fn func() {}
    "#,
        );
    }

    #[test]
    fn fail_if_mod_already_exists() {
        check_error(
            &["mod1/foo.rs"],
            "mod2",
            r#"
        //- main.rs
            mod mod1;
            mod mod2;
        //- mod1/mod.rs
            mod foo;
        //- mod2/mod.rs
            mod foo { pub fn func_original() {} }
        //- mod1/foo.rs
            pub fn func() {}
        "#,
        );
    }

    // in this case we run default processor
    #[test]
    fn target_directory_not_owned_by_mod() {
        check_dialog_ok(
            &["mod1/foo.rs"],
            "mod2",
            r#"
        //- main.rs
            mod mod1;
        //- mod1/mod.rs
            mod foo;
        //- mod1/foo.rs
            pub fn func() {}
        "#,
            r#"
        //- main.rs
            mod mod1;
        //- mod1/mod.rs
            mod foo;
        //- mod2/foo.rs
            pub fn func() {}
        "#,
        );
    }

    #[test]
    fn move_multiple_files() {
        check(
            &["mod1/foo1.rs", "mod1/foo2.rs"],
            "mod2",
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        mod foo1;
        mod foo2;
    //- mod2.rs
    //- mod1/foo1.rs
        pub fn func1() {}
    //- mod1/foo2.rs
        pub fn func2() {}
    "#,
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
    //- mod2.rs
        mod foo1;
        mod foo2;
    //- mod2/foo1.rs
        pub fn func1() {}
    //- mod2/foo2.rs
        pub fn func2() {}
    "#,
        );
    }

    #[test]
    fn move_directory_containing_one_file() {
        check(
            &["foo"],
            "mod2",
            r#"
    //- main.rs
        mod foo;
        mod mod2;
    //- mod2/mod.rs
    //- foo/mod.rs
        fn func() {}
    "#,
            r#"
    //- main.rs
        mod mod2;
    //- mod2/mod.rs
        mod foo;
    //- mod2/foo/mod.rs
        fn func() {}
    "#,
        );
    }

    #[test]
    fn move_directory_containing_two_files() {
        check(
            &["foo"],
            "mod2",
            r#"
    //- main.rs
        mod foo;
        mod mod2;
    //- mod2/mod.rs
    //- foo/mod.rs
        mod inner;
    //- foo/inner.rs
        fn inner_func() {}
    "#,
            r#"
    //- main.rs
        mod mod2;
    //- mod2/mod.rs
        mod foo;
    //- mod2/foo/mod.rs
        mod inner;
    //- mod2/foo/inner.rs
        fn inner_func() {}
    "#,
        );
    }

    #[test]
    fn move_directory_when_owning_file_is_outside() {
        check(
            &["foo"],
            "mod2",
            r#"
    //- main.rs
        mod foo;
        mod mod2;
    //- mod2/mod.rs
    //- foo.rs
        mod inner;
    //- foo/inner.rs
        fn inner_func() {}
    "#,
            r#"
    //- main.rs
        mod mod2;
    //- mod2/mod.rs
        mod foo;
    //- mod2/foo.rs
        mod inner;
    //- mod2/foo/inner.rs
        fn inner_func() {}
    "#,
        );
    }

    #[test]
    fn move_file_when_it_is_outside_owning_directory() {
        check(
            &["foo"],
            "mod2",
            r#"
    //- main.rs
        mod foo;
        mod mod2;
    //- mod2/mod.rs
    //- foo.rs
        mod inner;
    //- foo/inner.rs
        fn inner_func() {}
    "#,
            r#"
    //- main.rs
        mod mod2;
    //- mod2/mod.rs
        mod foo;
    //- mod2/foo.rs
        mod inner;
    //- mod2/foo/inner.rs
        fn inner_func() {}
    "#,
        );
    }

    #[test]
    fn move_both_file_and_directory_when_file_is_outside_owning_directory() {
        check(
            &["foo", "foo.rs"],
            "mod2",
            r#"
    //- main.rs
        mod foo;
        mod mod2;
    //- mod2/mod.rs
    //- foo.rs
        mod inner;
    //- foo/inner.rs
        fn inner_func() {}
    "#,
            r#"
    //- main.rs
        mod mod2;
    //- mod2/mod.rs
        mod foo;
    //- mod2/foo.rs
        mod inner;
    //- mod2/foo/inner.rs
        fn inner_func() {}
    "#,
        );
    }

    #[test]
    fn self_reference_from_child_mod_of_moved_file() {
        check(
            &["foo"],
            "mod2",
            r#"
    //- main.rs
        mod foo;
        mod mod2;
    //- mod2/mod.rs
    //- foo.rs
        mod inner;
        fn foo_func() {}
    //- foo/inner.rs
        fn inner_func() {
            use crate::foo;
            foo::foo_func();
        }
    "#,
            r#"
    //- main.rs
        mod mod2;
    //- mod2/mod.rs
        mod foo;
    //- mod2/foo.rs
        mod inner;
        fn foo_func() {}
    //- mod2/foo/inner.rs
        fn inner_func() {
            use crate::mod2::foo;
            foo::foo_func();
        }
    "#,
        );
    }

    #[test]
    fn add_mod_declaration_after_doc_comments() {
        check(
            &["mod1/foo.rs"],
            "mod2",
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        mod foo;
    //- mod2.rs
        //! comment
    //- mod1/foo.rs
        pub fn func() {}
    "#,
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
    //- mod2.rs
        //! comment
        mod foo;
    //- mod2/foo.rs
        pub fn func() {}
    "#,
        );
    }
}

mod visibility {
    use super::super::harness::*;

    #[test]
    fn outside_reference_to_private_item_in_old_parent_module() {
        check_conflicts(
            &["mod1/foo.rs"],
            "mod2",
            r#"
        //- main.rs
            mod mod1;
            mod mod2;
        //- mod1/mod.rs
            mod foo;
            mod bar;  // private
        //- mod2/mod.rs
        //- mod1/foo.rs
            pub fn func() {
                super::bar::bar_func();
            }
        //- mod1/bar.rs
            pub fn bar_func() {}
        "#,
        );
    }

    #[test]
    fn outside_reference_to_item_which_has_pub_in_old_parent_mod_visibility() {
        check_conflicts(
            &["mod1/foo.rs"],
            "mod2",
            r#"
        //- main.rs
            mod mod1;
            mod mod2;
        //- mod1/mod.rs
            pub mod foo;
            pub mod bar;
        //- mod2/mod.rs
        //- mod1/foo.rs
            pub fn func() {
                super::bar::bar_func();
            }
        //- mod1/bar.rs
            pub(super) fn bar_func() {}  // private for mod2
        "#,
        );
    }

    #[test]
    fn outside_reference_to_item_in_parent_module_when_parent_module_is_private() {
        check_conflicts(
            &["mod1/mod1_inner/foo.rs"],
            "mod2",
            r#"
        //- main.rs
            mod mod1 {
                mod mod1_inner {
                    pub fn mod1_inner_func() {}
                    mod foo;
                }
            }
            mod mod2 {}
        //- mod1/mod1_inner/foo.rs
            use super::*;

            pub fn func() {
                mod1_inner_func();
            }
        "#,
        );
    }

    #[test]
    fn outside_reference_to_item_in_parent_module_when_grandparent_module_is_private() {
        check_conflicts(
            &["inner1/inner2/mod1/foo.rs"],
            "mod2",
            r#"
        //- main.rs
            mod inner1 {
                mod inner2 {  // private
                    pub mod mod1 {
                        pub mod foo;
                        pub fn mod1_func() {}
                    }
                }
            }
            mod mod2 {}
        //- inner1/inner2/mod1/foo.rs
            pub fn func() {
                super::mod1_func();
            }
        "#,
        );
    }

    #[test]
    fn outside_reference_to_item_in_grandparent_module_when_parent_module_is_private() {
        check(
            &["mod1/mod1_inner/foo.rs"],
            "mod2",
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        mod mod1_inner;  // private
        pub fn mod1_func() {}
    //- mod1/mod1_inner/mod.rs
        mod foo;
    //- mod2/mod.rs
    //- mod1/mod1_inner/foo.rs
        fn func() {
            super::super::mod1_func();
        }
    "#,
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        mod mod1_inner;  // private
        pub fn mod1_func() {}
    //- mod1/mod1_inner/mod.rs
    //- mod2/mod.rs
        mod foo;
    //- mod2/foo.rs
        use crate::mod1;

        fn func() {
            mod1::mod1_func();
        }
    "#,
        );
    }

    #[test]
    fn access_private_field_of_struct_in_old_parent_module() {
        check_conflicts(
            &["mod1/foo.rs"],
            "mod2",
            r#"
        //- main.rs
            mod mod1 {
                pub struct A { field: i32 }
                pub mod foo;
            }
            mod mod2 {}
        //- mod1/foo.rs
            pub fn func(a: crate::mod1::A) {
                a.field;
            }
        "#,
        );
    }

    #[test]
    fn construct_struct_with_private_field_from_old_parent_module() {
        check_conflicts(
            &["mod1/foo.rs"],
            "mod2",
            r#"
        //- main.rs
            mod mod1 {
                pub mod foo;
                pub struct A { field: i32 }
            }
            mod mod2 {}
        //- mod1/foo.rs
            pub fn func() {
                let _ = crate::mod1::A { field: 0 };
            }
        "#,
        );
    }

    #[test]
    fn construct_struct_with_private_field_from_old_parent_module_using_shorthand() {
        check_conflicts(
            &["mod1/foo.rs"],
            "mod2",
            r#"
        //- main.rs
            mod mod1 {
                pub mod foo;
                pub struct A { field: i32 }
            }
            mod mod2 {}
        //- mod1/foo.rs
            pub fn func() {
                let field = 1;
                let _ = crate::mod1::A { field };
            }
        "#,
        );
    }

    #[test]
    fn construct_struct_with_public_field_from_old_parent_module_using_shorthand() {
        check(
            &["mod1/foo.rs"],
            "mod2",
            r#"
    //- main.rs
        mod mod1;
        mod mod2 {}
    //- mod1/mod.rs
        pub struct A { pub field: i32 }
        mod foo;
    //- mod1/foo.rs
        pub fn func() {
            let field = 1;
            let _ = crate::mod1::A { field };
        }
    "#,
            r#"
    //- main.rs
        mod mod1;
        mod mod2 { mod foo; }
    //- mod1/mod.rs
        pub struct A { pub field: i32 }
    //- mod2/foo.rs
        pub fn func() {
            let field = 1;
            let _ = crate::mod1::A { field };
        }
    "#,
        );
    }

    #[test]
    fn construct_struct_with_private_field_from_old_parent_module_using_type_alias() {
        check_conflicts(
            &["mod1/foo.rs"],
            "mod2",
            r#"
        //- main.rs
            mod mod1 {
                pub mod foo;
                pub struct Bar { field: i32 }
                pub type BarAlias = Bar;
            }
            mod mod2 {}
        //- mod1/foo.rs
            pub fn func() {
                let _ = crate::mod1::BarAlias { field: 0 };
            }
        "#,
        );
    }

    #[test]
    fn destructuring_struct_with_private_field_1() {
        check_conflicts(
            &["mod1/foo.rs"],
            "mod2",
            r#"
        //- main.rs
            mod mod1 {
                pub mod foo;
                pub struct Foo { x: i32 }
            }
            mod mod2 {}
        //- mod1/foo.rs
            pub fn func(foo: crate::mod1::Foo) {
                let crate::mod1::Foo { x } = foo;
            }
        "#,
        );
    }

    #[test]
    fn destructuring_struct_with_private_field_2() {
        check(
            &["mod1/foo.rs"],
            "mod2",
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        pub mod foo;
        pub struct Foo {
            pub field1: i32,
            field2: i32,
        }
    //- mod2/mod.rs
    //- mod1/foo.rs
        pub fn func(foo: crate::mod1::Foo) {
            let crate::mod1::Foo { field1, .. } = foo;
        }
    "#,
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        pub struct Foo {
            pub field1: i32,
            field2: i32,
        }
    //- mod2/mod.rs
        pub mod foo;
    //- mod2/foo.rs
        pub fn func(foo: crate::mod1::Foo) {
            let crate::mod1::Foo { field1, .. } = foo;
        }
    "#,
        );
    }

    #[test]
    fn destructuring_struct_with_private_field_using_type_alias() {
        check_conflicts(
            &["mod1/foo.rs"],
            "mod2",
            r#"
        //- main.rs
            mod mod1 {
                pub mod foo;
                pub struct Foo { x: i32 }
                pub type Bar = Foo;
            }
            mod mod2 {}
        //- mod1/foo.rs
            pub fn func(foo: crate::mod1::Bar) {
                let crate::mod1::Bar { x } = foo;
            }
        "#,
        );
    }

    #[test]
    fn destructuring_tuple_struct_with_private_field() {
        check_conflicts(
            &["mod1/foo.rs"],
            "mod2",
            r#"
        //- main.rs
            mod mod1 {
                pub mod foo;
                pub struct Foo(i32);  // private field
            }
            mod mod2 {}
        //- mod1/foo.rs
            pub fn func(foo: crate::mod1::Foo) {
                let crate::mod1::Foo(x) = foo;
            }
        "#,
        );
    }

    #[test]
    fn inside_reference_when_new_parent_module_is_private() {
        check_conflicts(
            &["mod1/foo.rs"],
            "mod2/mod2_inner",
            r#"
        //- main.rs
            mod mod1;
            mod mod2;
        //- mod1/mod.rs
            mod foo;
            use foo::func;
        //- mod2/mod.rs
            mod mod2_inner;  // private
        //- mod2/mod2_inner/mod.rs
        //- mod1/foo.rs
            pub fn func() {}
        "#,
        );
    }

    #[test]
    fn add_pub_to_moved_file_mod_declaration_if_necessary_1() {
        check(
            &["mod1/foo.rs"],
            "mod2",
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        mod foo;
        mod bar {
            use super::foo;

            fn baz(_: foo::S) {}
        }
    //- mod2/mod.rs
    //- mod1/foo.rs
        fn func() {}
    "#,
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        mod bar {
            use crate::mod2::foo;

            fn baz(_: foo::S) {}
        }
    //- mod2/mod.rs
        pub mod foo;
    //- mod2/foo.rs
        fn func() {}
    "#,
        );
    }

    #[test]
    fn add_pub_to_moved_file_mod_declaration_if_necessary_2() {
        check(
            &["mod1/foo.rs"],
            ".",
            r#"
    //- main.rs
        mod mod1;
    //- mod1/mod.rs
        mod foo;
        mod bar {
            use super::foo;

            fn baz(_: foo::S) {}
        }
    //- mod1/foo.rs
        fn func() {}
    "#,
            r#"
    //- main.rs
        mod mod1;
        mod foo;
    //- mod1/mod.rs
        mod bar {
            use crate::foo;

            fn baz(_: foo::S) {}
        }
    //- foo.rs
        fn func() {}
    "#,
        );
    }

    #[test]
    fn change_scope_for_pub_in_visibility() {
        check(
            &["inner1/inner2/inner3/mod1/foo.rs"],
            "inner1/inner2/mod2",
            r#"
    //- main.rs
        mod inner1 {
            mod inner2 {
                mod inner3 {
                    mod mod1;
                }
                mod mod2;
            }
        }
    //- inner1/inner2/inner3/mod1/mod.rs
        pub(super) mod foo;
    //- inner1/inner2/mod2/mod.rs
    //- inner1/inner2/inner3/mod1/foo.rs
        pub(crate) fn func1() {}
        pub(self) fn func2() {}
        pub(super) fn func3() {}
        pub(in super::super) fn func4() {}
        pub(in crate::inner1) fn func5() {}
    "#,
            r#"
    //- main.rs
        mod inner1 {
            mod inner2 {
                mod inner3 {
                    mod mod1;
                }
                mod mod2;
            }
        }
    //- inner1/inner2/inner3/mod1/mod.rs
    //- inner1/inner2/mod2/mod.rs
        pub(in crate::inner1::inner2) mod foo;
    //- inner1/inner2/mod2/foo.rs
        pub(crate) fn func1() {}
        pub(self) fn func2() {}
        pub(in crate::inner1::inner2) fn func3() {}
        pub(in crate::inner1::inner2) fn func4() {}
        pub(in crate::inner1) fn func5() {}
    "#,
        );
    }

    #[test]
    fn no_visibility_conflicts_when_move_to_inner_directory() {
        check(
            &["foo.rs"],
            "mod2",
            r#"
    //- main.rs
        mod mod2;
        mod foo;
    //- mod2/mod.rs
    //- foo.rs
        struct A { field: u32 }

        pub fn func() {
            let a = A { field: 1 };
            let x = a.field;
        }
    "#,
            r#"
    //- main.rs
        mod mod2;
    //- mod2/mod.rs
        mod foo;
    //- mod2/foo.rs
        struct A { field: u32 }

        pub fn func() {
            let a = A { field: 1 };
            let x = a.field;
        }
    "#,
        );
    }

    #[test]
    fn no_visibility_conflicts_when_moved_file_use_self_items() {
        check(
            &["mod1/foo.rs"],
            "mod2",
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        mod foo;
    //- mod2/mod.rs
    //- mod1/foo.rs
        struct Foo1(u32);
        struct Foo2 { field: u32 }
        fn func() {}

        fn test() {
            func();
            let foo1 = Foo1(0);
            let Foo1(x) = foo1;
            let foo2 = Foo2 { field: 0 };
            let Foo2 { field } = foo2;
        }
    "#,
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
    //- mod2/mod.rs
        mod foo;
    //- mod2/foo.rs
        struct Foo1(u32);
        struct Foo2 { field: u32 }
        fn func() {}

        fn test() {
            func();
            let foo1 = Foo1(0);
            let Foo1(x) = foo1;
            let foo2 = Foo2 { field: 0 };
            let Foo2 { field } = foo2;
        }
    "#,
        );
    }
}

mod multiple_files {
    use super::super::harness::*;

    #[test]
    fn simple() {
        check(
            &["mod1/foo1.rs", "mod1/foo2.rs"],
            "mod2",
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        mod foo1;
        mod foo2;
    //- mod2.rs
    //- mod1/foo1.rs
        fn func1() {}
    //- mod1/foo2.rs
        fn func2() {}
    "#,
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
    //- mod2.rs
        mod foo1;
        mod foo2;
    //- mod2/foo1.rs
        fn func1() {}
    //- mod2/foo2.rs
        fn func2() {}
    "#,
        );
    }

    #[test]
    fn move_directory_and_file() {
        check(
            &["mod1/foo1", "mod1/foo2.rs"],
            "mod2",
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        mod foo1;
        mod foo2;
    //- mod2.rs
    //- mod1/foo1/mod.rs
        fn func1() {}
    //- mod1/foo2.rs
        fn func2() {}
    "#,
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
    //- mod2.rs
        mod foo1;
        mod foo2;
    //- mod2/foo1/mod.rs
        fn func1() {}
    //- mod2/foo2.rs
        fn func2() {}
    "#,
        );
    }

    #[test]
    fn move_files_with_cross_self_references() {
        check(
            &["mod1/foo1.rs", "mod1/foo2.rs"],
            "mod2",
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        mod foo1;
        mod foo2;
    //- mod2.rs
    //- mod1/foo1.rs
        pub fn func1() {
            crate::mod1::foo2::func2();
        }
    //- mod1/foo2.rs
        pub fn func2() {
            crate::mod1::foo1::func1();
        }
    "#,
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
    //- mod2.rs
        mod foo1;
        mod foo2;
    //- mod2/foo1.rs
        pub fn func1() {
            crate::mod2::foo2::func2();
        }
    //- mod2/foo2.rs
        pub fn func2() {
            crate::mod2::foo1::func1();
        }
    "#,
        );
    }

    #[test]
    fn can_t_move_non_rust_file() {
        check_cant_move(
            &["foo.txt"],
            "target",
            r#"
    //- foo.txt
        // foo content
    "#,
        );
    }

    // TODO: Actually would be nice to handle such move somehow
    #[test]
    fn can_t_move_rust_file_along_with_non_rust_file() {
        check_cant_move(
            &["mod1/foo1.rs", "mod1/foo2.txt"],
            "mod2",
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        mod foo1;
    //- mod2.rs
    //- mod1/foo1.rs
        fn func1() {}
    //- mod1/foo2.txt
        // foo2 content
    "#,
        );
    }
}

mod reexport {
    use super::super::harness::*;

    #[test]
    fn grandparent_module_under_reexport() {
        check_directory(
            "inner1/inner2/inner3/mod1/foo.rs",
            "inner1/inner2/inner3/mod2",
            &[
                (
                    "inner1/inner2/inner3/mod1/foo.rs",
                    r#"pub fn func() {}
"#,
                ),
                (
                    "inner1/inner2/inner3/mod1/mod.rs",
                    r#"pub mod foo;
"#,
                ),
                ("inner1/inner2/inner3/mod2/mod.rs", r#""#),
                (
                    "lib.rs",
                    r#"pub mod inner1 {
    pub use inner2::*;

    mod inner2 {
        pub mod inner3 {
            pub mod mod1;
            pub mod mod2;
        }
    }
}
mod usages {
    fn test1a() {
        crate::inner1::inner3::mod1::foo::func();
    }
    fn test1b() {
        use crate::inner1::inner3::mod1::foo::func;
    }
}

fn test2a() {
    inner1::inner3::mod1::foo::func();
}
fn test2b() {
    use inner1::inner3::mod1::foo::func;
}
"#,
                ),
                (
                    "main.rs",
                    r#"extern crate test_package;
fn test3a() {
    test_package::inner1::inner3::mod1::foo::func();
}
fn test3b() {
    use test_package::inner1::inner3::mod1::foo::func;
}
"#,
                ),
            ],
            &[
                (
                    "inner1/inner2/inner3/mod1/mod.rs",
                    r#"
"#,
                ),
                (
                    "inner1/inner2/inner3/mod2/foo.rs",
                    r#"pub fn func() {}
"#,
                ),
                (
                    "inner1/inner2/inner3/mod2/mod.rs",
                    r#"pub mod foo;
"#,
                ),
                (
                    "lib.rs",
                    r#"pub mod inner1 {
    pub use inner2::*;

    mod inner2 {
        pub mod inner3 {
            pub mod mod1;
            pub mod mod2;
        }
    }
}
mod usages {
    fn test1a() {
        crate::inner1::inner3::mod2::foo::func();
    }
    fn test1b() {
        use crate::inner1::inner3::mod2::foo::func;
    }
}

fn test2a() {
    inner1::inner3::mod2::foo::func();
}
fn test2b() {
    use inner1::inner3::mod2::foo::func;
}
"#,
                ),
                (
                    "main.rs",
                    r#"extern crate test_package;
fn test3a() {
    test_package::inner1::inner3::mod2::foo::func();
}
fn test3b() {
    use test_package::inner1::inner3::mod2::foo::func;
}
"#,
                ),
            ],
        );
    }

    // parent mod of moved file contains another mod, which has function mod1_func
    // parent mod reexport that function
    // moved file can't directly access mod1_func after move
    // but can through reexport
    #[test]
    fn outside_reference_to_reexported_item() {
        check(
            &["mod1/foo.rs"],
            "mod2",
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        pub use mod1_inner::mod1_func;
        mod mod1_inner {  // private
            pub fn mod1_func() {}
        }

        mod foo;
    //- mod2/mod.rs
    //- mod1/foo.rs
        fn func() {
            super::mod1_func();
        }
    "#,
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        pub use mod1_inner::mod1_func;
        mod mod1_inner {  // private
            pub fn mod1_func() {}
        }
    //- mod2/mod.rs
        mod foo;
    //- mod2/foo.rs
        use crate::mod1;

        fn func() {
            mod1::mod1_func();
        }
    "#,
        );
    }

    // moved file has function `func`,
    // which can't be directly accessed from 'usages' mod
    // but can through reexports
    #[test]
    fn moved_file_under_reexport_before_move() {
        check(
            &["inner/mod1/foo.rs"],
            "inner/mod2",
            r#"
    //- main.rs
        mod inner {
            mod mod1;  // private
            pub mod mod2;
            pub use mod1::*;
        }
        mod usages {
            fn test() {
                crate::inner::foo::func();
            }
        }
    //- inner/mod1/mod.rs
        pub mod foo;
    //- inner/mod2/mod.rs
    //- inner/mod1/foo.rs
        pub fn func() {}
    "#,
            r#"
    //- main.rs
        mod inner {
            mod mod1;  // private
            pub mod mod2;
            pub use mod1::*;
        }
        mod usages {
            fn test() {
                crate::inner::mod2::foo::func();
            }
        }
    //- inner/mod1/mod.rs
    //- inner/mod2/mod.rs
        pub mod foo;
    //- inner/mod2/foo.rs
        pub fn func() {}
    "#,
        );
    }

    #[test]
    fn moved_file_under_reexport_after_move() {
        check(
            &["inner/mod1/foo.rs"],
            "inner/mod2",
            r#"
    //- main.rs
        mod inner {
            pub mod mod1;
            mod mod2;  // private
            pub use mod2::*;
        }
        mod usages {
            fn test() {
                crate::inner::mod1::foo::func();
            }
        }
    //- inner/mod1/mod.rs
        pub mod foo;
    //- inner/mod2/mod.rs
        pub fn mod2_func() {}
    //- inner/mod1/foo.rs
        pub fn func() {}
    "#,
            r#"
    //- main.rs
        mod inner {
            pub mod mod1;
            mod mod2;  // private
            pub use mod2::*;
        }
        mod usages {
            fn test() {
                crate::inner::foo::func();
            }
        }
    //- inner/mod1/mod.rs
    //- inner/mod2/mod.rs
        pub mod foo;

        pub fn mod2_func() {}
    //- inner/mod2/foo.rs
        pub fn func() {}
    "#,
        );
    }

    #[test]
    fn both_parent_modules_under_reexport() {
        check(
            &["inner1/inner2/mod1/foo.rs"],
            "inner1/inner2/mod2",
            r#"
    //- main.rs
        mod inner1 {
            mod inner2 {
                pub mod mod1;
                pub mod mod2;
            }
            pub use inner2::*;
        }
        mod usages {
            fn test() {
                crate::inner1::mod1::foo::func();
            }
        }
    //- inner1/inner2/mod1/mod.rs
        pub mod foo;
    //- inner1/inner2/mod2/mod.rs
    //- inner1/inner2/mod1/foo.rs
        pub fn func() {}
    "#,
            r#"
    //- main.rs
        mod inner1 {
            mod inner2 {
                pub mod mod1;
                pub mod mod2;
            }
            pub use inner2::*;
        }
        mod usages {
            fn test() {
                crate::inner1::mod2::foo::func();
            }
        }
    //- inner1/inner2/mod1/mod.rs
    //- inner1/inner2/mod2/mod.rs
        pub mod foo;
    //- inner1/inner2/mod2/foo.rs
        pub fn func() {}
    "#,
        );
    }

    #[test]
    fn outside_references_to_item_in_old_parent_mod() {
        check(
            &["mod1/foo.rs"],
            "mod2",
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        pub mod inner1 {
            pub use inner2::*;
            mod inner2 {
                pub fn inner2_func() {}
            }
            pub fn inner1_func() {}
        }
        mod foo;

        pub fn mod1_func() {}
    //- mod2/mod.rs
    //- mod1/foo.rs
        mod test1 {
            fn func() {
                super::super::mod1_func();
                super::super::inner1::inner1_func();
                super::super::inner1::inner2_func();
            }
        }
        fn test2() {
            use super::inner1::inner2_func;
            inner2_func();
        }
        fn test3() {
            use super::inner1::*;
            inner2_func();
        }
    "#,
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        pub mod inner1 {
            pub use inner2::*;
            mod inner2 {
                pub fn inner2_func() {}
            }
            pub fn inner1_func() {}
        }

        pub fn mod1_func() {}
    //- mod2/mod.rs
        mod foo;
    //- mod2/foo.rs
        mod test1 {
            use crate::mod1;
            use crate::mod1::inner1;

            fn func() {
                mod1::mod1_func();
                inner1::inner1_func();
                inner1::inner2_func();
            }
        }
        fn test2() {
            use crate::mod1::inner1::inner2_func;
            inner2_func();
        }
        fn test3() {
            use crate::mod1::inner1::*;
            inner2_func();
        }
    "#,
        );
    }

    #[test]
    fn outside_references_to_item_in_new_parent_mod() {
        check(
            &["mod1/foo.rs"],
            "mod2",
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        mod foo;
    //- mod2/mod.rs
        pub mod inner1 {
            use inner2::*;
            mod inner2 {
                pub fn inner2_func() {}
            }
            pub fn inner1_func() {}
        }
        pub fn mod2_func() {}
    //- mod1/foo.rs
        fn func() {
            crate::mod2::mod2_func();
            crate::mod2::inner1::inner1_func();
            crate::mod2::inner1::inner2_func();
        }
    "#,
            r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
    //- mod2/mod.rs
        mod foo;

        pub mod inner1 {
            use inner2::*;
            mod inner2 {
                pub fn inner2_func() {}
            }
            pub fn inner1_func() {}
        }
        pub fn mod2_func() {}
    //- mod2/foo.rs
        fn func() {
            crate::mod2::mod2_func();
            crate::mod2::inner1::inner1_func();
            crate::mod2::inner1::inner2_func();
        }
    "#,
        );
    }
}
