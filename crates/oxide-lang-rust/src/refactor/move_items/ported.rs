//! intellij-rust's `RsMoveTopLevelItemsTest` and
//! `RsMoveTopLevelItemsSelectionTest` (MIT; see `../LICENSE-intellij-rust`),
//! ported: the same fixtures before and after. Modified: Kotlin to Rust.

use super::harness::{check, check_conflicts, check_create_file, check_no_conflicts};

#[test]
fn simple() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo/*caret*/() {}
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            fn foo() {}
        }
    "#,
    );
}

#[test]
fn item_with_same_name_exists_in_new_mod_1() {
    check_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo/*caret*/() {}
        }
        mod mod2/*target*/ {
            fn foo() {}
        }
    "#,
    );
}

#[test]
fn item_with_same_name_exists_in_new_mod_2() {
    check_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo/*caret*/() {}
        }
        mod mod2/*target*/ {
            struct foo;
        }
    "#,
    );
}

#[test]
fn item_with_same_name_exists_in_new_mod_3() {
    check_no_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo/*caret*/() {}
        }
        mod mod2/*target*/ {
            struct foo {}
        }
    "#,
    );
}

#[test]
fn outside_reference_to_private_item_of_old_mod() {
    check_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo/*caret*/() { bar(); }
            fn bar() {}
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn outside_reference_to_item_which_has_pub_in_old_parent_mod_visibility() {
    check_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo/*caret*/() { bar::bar_func(); }
            pub mod bar {
                pub(super) fn bar_func() {}  // private for mod2
            }
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn outside_reference_to_private_method_of_struct_in_old_mod_using_ufcs() {
    check_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo/*caret*/() { Bar::bar(); }
            pub struct Bar {}
            impl Bar {
                fn bar() {}  // private
            }
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn outside_reference_to_public_method_of_struct_in_old_mod_using_ufcs() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo/*caret*/() { Bar::bar(); }
            pub struct Bar {}
            impl Bar {
                pub fn bar() {}  // public
            }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Bar {}
            impl Bar {
                pub fn bar() {}  // public
            }
        }
        mod mod2 {
            use crate::mod1::Bar;

            fn foo() { Bar::bar(); }
        }
    "#,
    );
}

#[test]
fn inside_reference_when_new_mod_is_private() {
    check_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            fn bar() { foo(); }
            fn foo/*caret*/() {}
        }
        mod inner {
            // private
            mod mod2/*target*/ {}
        }
    "#,
    );
}

#[test]
fn inside_reference_from_other_crate_when_new_mod_is_private() {
    check_conflicts(
        r#"
    //- lib.rs
        pub fn foo/*caret*/() {}
        mod mod1/*target*/ {}
    //- main.rs
        fn main() {
            test_package::foo();
        }
    "#,
    );
}

#[test]
fn inside_reference_to_private_field() {
    check_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Foo/*caret*/ { field: i32 }
            fn bar(foo: &Foo) { let _ = &foo.field; }
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn inside_reference_to_public_field() {
    check_no_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Foo/*caret*/ { pub field: i32 }
            fn bar(foo: &Foo) { let _ = &foo.field; }
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn inside_reference_to_private_field_in_constructor() {
    check_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Foo/*caret*/ { field: i32 }
            fn bar() { let _ = Foo { field: 0 }; }
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn inside_reference_to_public_field_in_constructor() {
    check_no_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Foo/*caret*/ { pub field: i32 }
            fn bar() { let _ = Foo { field: 0 }; }
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn inside_reference_to_private_field_in_destructuring() {
    check_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Foo/*caret*/ { field: i32 }
            fn bar(foo: &Foo) { let Foo { field } = foo; }
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn inside_reference_to_public_field_in_destructuring() {
    check_no_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Foo/*caret*/ { pub field: i32 }
            fn bar(foo: &Foo) { let Foo { field } = foo; }
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn inside_reference_to_private_field_in_destructuring_using_type_alias() {
    check_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Foo/*caret*/ { field: i32 }
            type Bar = Foo;
            fn bar(foo: &Bar) { let Bar { field } = foo; }
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn inside_reference_to_public_field_in_destructuring_using_type_alias() {
    check_no_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Foo/*caret*/ { pub field: i32 }
            type Bar = Foo;
            fn bar(foo: &Bar) { let Bar { field } = foo; }
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn inside_reference_to_private_field_of_tuple_struct_in_destructuring_1() {
    check_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Foo/*caret*/(i32);
            fn bar(foo: &Foo) { let Foo(_) = foo; }
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn inside_reference_to_private_field_of_tuple_struct_in_destructuring_2() {
    check_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Foo/*caret*/(pub i32, i32);
            fn bar(foo: &Foo) { let Foo(_, ..) = foo; }
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn inside_reference_to_public_field_of_tuple_struct_in_destructuring() {
    check_no_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Foo/*caret*/(pub i32);
            fn bar(foo: &Foo) { let Foo(_) = foo; }
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn inside_reference_to_private_method() {
    check_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Foo {}
            impl Foo/*caret*/ {
                fn func(&self) {}
            }
            fn bar(foo: &Foo) { foo.func(); }
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn inside_reference_to_public_method() {
    check_no_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Foo {}
            impl Foo/*caret*/ {
                pub fn func(&self) {}
            }
            fn bar(foo: &Foo) { foo.func(); }
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn inside_reference_to_private_method_ufcs() {
    check_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Foo {}
            impl Foo/*caret*/ {
                fn func() {}
            }
            fn bar() { Foo::func(); }
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn inside_reference_to_public_method_ufcs() {
    check_no_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Foo {}
            impl Foo/*caret*/ {
                pub fn func() {}
            }
            fn bar() { Foo::func(); }
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn inside_reference_to_enum_variant() {
    check_no_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            pub enum Foo/*caret*/ { Foo1, Foo2 }
            fn bar() { let _ = Foo::Foo1; }
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn self_references_to_private_method_and_fields() {
    check_no_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            struct Foo1/*caret*/ { field: i32 }
            fn bar1/*caret*/() {
                let foo1 = Foo1 { field: 0 };
                let _ = foo1.field;
                let Foo { field } = foo1;
            }
            struct Foo2/*caret*/(i32);
            fn bar2/*caret*/() {
                let foo2 = Foo2(0);
                let _ = foo2.field;
                let Foo2(_) = foo2;
            }
            struct Foo3/*caret*/ {}
            impl Foo3/*caret*/ {
                fn func(&self) {}
            }
            fn bar3/*caret*/(foo: &Foo3) {
                Foo3::func(foo);
                foo.func();
            }
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn outside_reference_to_reexported_function_in_private_mod() {
    check_no_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            pub use mod1_inner::*;
            mod mod1_inner {
                pub fn bar() {}
            }
            fn foo/*caret*/() { mod1_inner::bar(); }
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn outside_reference_to_method_of_reexported_struct_in_private_mod() {
    check_no_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            pub use mod1_inner::*;
            mod mod1_inner {
                pub struct Bar;
                impl Bar {
                    pub fn bar() {}
                }
            }
            fn foo/*caret*/() { mod1_inner::Bar::bar(); }
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn no_exception_when_source_file_has_reference_to_expanded_item() {
    check_no_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo/*caret*/() {}
            fn bar(s: Struct) {
                s.field;
            }

            macro_rules! gen_struct {
                () => { struct Struct { field: i32 } };
            }
            gen_struct!();
        }
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn add_pub_to_moved_items_if_necessary() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            mod foo1/*caret*/ { pub fn foo1_func() {} }
            fn foo2/*caret*/() {}
            struct Foo3/*caret*/ {}
            struct Foo4/*caret*/ { pub field: i32 }
            struct Foo5/*caret*/ { pub field: i32 }
            struct Foo6/*caret*/(pub i32);
            struct Foo7/*caret*/(pub i32);
            fn bar() {
                foo1::foo1_func();
                foo2();
                let _ = Foo3 {};
                let _ = Foo4 { field: 0 };
                let Foo5 { field: _ } = None.unwrap();
                let _ = Foo6(0);
                let Foo7(_) = None.unwrap();
            }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            use crate::mod2;
            use crate::mod2::{foo1, Foo3, Foo4, Foo5, Foo6, Foo7};

            fn bar() {
                foo1::foo1_func();
                mod2::foo2();
                let _ = Foo3 {};
                let _ = Foo4 { field: 0 };
                let Foo5 { field: _ } = None.unwrap();
                let _ = Foo6(0);
                let Foo7(_) = None.unwrap();
            }
        }
        mod mod2 {
            pub mod foo1 { pub fn foo1_func() {} }

            pub fn foo2() {}

            pub struct Foo3 {}

            pub struct Foo4 { pub field: i32 }

            pub struct Foo5 { pub field: i32 }

            pub struct Foo6(pub i32);

            pub struct Foo7(pub i32);
        }
    "#,
    );
}

#[test]
fn add_pub_to_moved_items_if_necessary_when_items_has_doc_comments() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            // comment 1
            #[rustfmt::attr1]
            fn foo1/*caret*/() {}
            /// comment 2
            #[rustfmt::attr2]
            struct Foo2/*caret*/ {}
            fn bar() {
                foo1();
                let _ = Foo2 {};
            }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            use crate::mod2;
            use crate::mod2::Foo2;

            fn bar() {
                mod2::foo1();
                let _ = Foo2 {};
            }
        }
        mod mod2 {
            // comment 1
            #[rustfmt::attr1]
            pub fn foo1() {}

            /// comment 2
            #[rustfmt::attr2]
            pub struct Foo2 {}
        }
    "#,
    );
}

#[test]
fn add_pub_to_moved_items_if_necessary_when_moving_to_other_crate() {
    check(
        r#"
    //- main.rs
        mod mod1 {
            fn foo1/*caret*/() {}
            pub(self) fn foo2/*caret*/() {}
            pub(in mod1) fn foo3/*caret*/() {}
            fn bar() {
                foo1();
                foo2();
                foo3();
            }
        }
    //- lib.rs
        /*target*/
    "#,
        r#"
    //- main.rs
        mod mod1 {
            fn bar() {
                test_package::foo1();
                test_package::foo2();
                test_package::foo3();
            }
        }
    //- lib.rs
        pub fn foo1() {}

        pub fn foo2() {}

        pub fn foo3() {}
    "#,
    );
}

#[test]
fn change_scope_for_pub_in_visibility() {
    check(
        r#"
    //- lib.rs
        mod inner1 {
            mod inner2 {
                mod inner3 {
                    mod mod1 {
                        pub(crate) fn foo1/*caret*/() {}
                        pub(self) fn foo2/*caret*/() {}
                        pub(super) fn foo3/*caret*/() {}
                        pub(in super::super) fn foo4/*caret*/() {}
                        pub(in crate::inner1) fn foo5/*caret*/() {}
                    }
                }
                mod mod2/*target*/ {}
            }
        }
    "#,
        r#"
    //- lib.rs
        mod inner1 {
            mod inner2 {
                mod inner3 {
                    mod mod1 {}
                }
                mod mod2 {
                    pub(crate) fn foo1() {}

                    pub(self) fn foo2() {}

                    pub(in crate::inner1::inner2) fn foo3() {}

                    pub(in crate::inner1::inner2) fn foo4() {}

                    pub(in crate::inner1) fn foo5() {}
                }
            }
        }
    "#,
    );
}

#[test]
fn move_inherent_impl_without_struct_to_different_crate_1() {
    check_conflicts(
        r#"
    //- lib.rs
        pub struct Foo {}
        impl Foo/*caret*/ {}
    //- main.rs
        pub mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn move_inherent_impl_without_struct_to_different_crate_2() {
    check_conflicts(
        r#"
    //- lib.rs
        pub mod foo1 {
            pub struct Foo {}
        }
        pub mod foo2/*caret*/ {
            use crate::foo1::Foo;
            impl Foo {}
        }
    //- main.rs
        pub mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn move_inherent_impl_without_struct_to_same_crate() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Foo {}
            impl Foo/*caret*/ {}
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Foo {}
        }
        mod mod2 {
            use crate::mod1::Foo;

            impl Foo {}
        }
    "#,
    );
}

#[test]
fn move_inherent_impl_together_with_struct() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            struct Foo/*caret*/ {}
            impl/*caret*/ Foo {}
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            struct Foo {}

            impl Foo {}
        }
    "#,
    );
}

#[test]
fn move_struct_without_inherent_impl_to_different_crate_1() {
    check_conflicts(
        r#"
    //- main.rs
        pub struct Foo/*caret*/ {}
        impl Foo {}
    //- lib.rs
        pub mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn move_struct_without_inherent_impl_to_different_crate_2() {
    check_conflicts(
        r#"
    //- main.rs
        pub mod foo1/*caret*/ {
            pub struct Foo {}
        }
        pub mod foo2 {
            use crate::foo1::Foo;
            impl Foo {}
        }
    //- lib.rs
        pub mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn move_struct_without_inherent_impl_to_same_crate() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            struct Foo/*caret*/ {}
            impl Foo {}
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            use crate::mod2::Foo;

            impl Foo {}
        }
        mod mod2 {
            pub struct Foo {}
        }
    "#,
    );
}

#[test]
fn move_struct_with_inherent_impl_to_different_crate() {
    check(
        r#"
    //- main.rs
        mod mod1 {
            struct Foo/*caret*/ {}
            impl Foo/*caret*/ {}
        }
    //- lib.rs
        mod mod2/*target*/ {}
    "#,
        r#"
    //- main.rs
        mod mod1 {}
    //- lib.rs
        mod mod2 {
            struct Foo {}

            impl Foo {}
        }
    "#,
    );
}

#[test]
fn move_trait_impl_without_trait_to_different_crate_1() {
    check_conflicts(
        r#"
    //- lib.rs
        pub trait Foo {}
        impl Foo for ()/*caret*/ {}
    //- main.rs
        pub mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn move_trait_impl_without_trait_to_different_crate_2() {
    check_conflicts(
        r#"
    //- lib.rs
        pub mod mod1 {
            pub trait Foo {}
            impl Foo for Bar/*caret*/ {}
            pub struct Bar {}
        }
    //- main.rs
        pub mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn move_trait_impl_without_trait_to_different_crate_3() {
    check_conflicts(
        r#"
    //- lib.rs
        pub mod mod1 {
            pub trait Foo<T> {}
            impl Foo<Bar2> for Bar1/*caret*/ {}
            pub struct Bar1 {}
            pub struct Bar2 {}
        }
    //- main.rs
        pub mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn move_trait_impl_with_implementing_type_to_different_crate_1() {
    check_no_conflicts(
        r#"
    //- lib.rs
        pub mod mod1 {
            pub trait Foo {}
            impl Foo for Bar/*caret*/ {}
            pub struct Bar/*caret*/ {}
        }
    //- main.rs
        pub mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn move_trait_impl_with_implementing_type_to_different_crate_2() {
    check_no_conflicts(
        r#"
    //- lib.rs
        pub mod mod1 {
            pub trait Foo<T> {}
            impl Foo<Bar> for ()/*caret*/ {}
            pub struct Bar/*caret*/ {}
        }
    //- main.rs
        pub mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn move_trait_with_trait_impl_to_different_crate() {
    check_no_conflicts(
        r#"
    //- lib.rs
        pub mod mod1 {
            pub trait Foo/*caret*/ {}
            impl Foo for ()/*caret*/ {}
        }
    //- main.rs
        pub mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn spaces_1() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            const C1/*caret*/: i32 = 0;
            const C2/*caret*/: i32 = 0;
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            const C1: i32 = 0;
            const C2: i32 = 0;
        }
    "#,
    );
}

#[test]
fn spaces_2() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            const C1/*caret*/: i32 = 0;
            const C2: i32 = 0;
            const C3/*caret*/: i32 = 0;
            const C4: i32 = 0;
        }
        mod mod2/*target*/ {
            const D1: i32 = 0;
            const D2: i32 = 0;
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            const C2: i32 = 0;
            const C4: i32 = 0;
        }
        mod mod2 {
            const D1: i32 = 0;
            const D2: i32 = 0;
            const C1: i32 = 0;
            const C3: i32 = 0;
        }
    "#,
    );
}

// spaces before moved items are moved to new file
#[test]
fn spaces_3() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            const C0: i32 = 0;

            const C1/*caret*/: i32 = 0;
            const C2: i32 = 0;


            const C3/*caret*/: i32 = 0;
            const C4: i32 = 0;
            const C5/*caret*/: i32 = 0;
        }
        mod mod2/*target*/ {
            const D1: i32 = 0;
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            const C0: i32 = 0;
            const C2: i32 = 0;
            const C4: i32 = 0;
        }
        mod mod2 {
            const D1: i32 = 0;

            const C1: i32 = 0;


            const C3: i32 = 0;
            const C5: i32 = 0;
        }
    "#,
    );
}

// spaces after moved items are kept in old file
#[test]
fn spaces_4() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            const C0: i32 = 0;
            const C1/*caret*/: i32 = 0;

            const C2: i32 = 0;
            const C3/*caret*/: i32 = 0;


            const C4: i32 = 0;
            const C5/*caret*/: i32 = 0;
        }
        mod mod2/*target*/ {
            const D1: i32 = 0;
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            const C0: i32 = 0;

            const C2: i32 = 0;


            const C4: i32 = 0;
        }
        mod mod2 {
            const D1: i32 = 0;
            const C1: i32 = 0;
            const C3: i32 = 0;
            const C5: i32 = 0;
        }
    "#,
    );
}

// looks like these two tests always pass,
// regardless of actual behaviour in real IDEA
#[test]
fn remove_double_newline_at_end_of_target_file() {
    check(
        r#"
    //- lib.rs
        mod mod1;
        mod mod2;
    //- mod1.rs
        fn foo/*caret*/() {}

        fn mod1_func() {}
    //- mod2.rs
        /*target*/fn mod2_func() {}
    "#,
        r#"
    //- lib.rs
        mod mod1;
        mod mod2;
    //- mod1.rs
        fn mod1_func() {}
    //- mod2.rs
        fn mod2_func() {}

        fn foo() {}
    "#,
    );
}

#[test]
fn remove_double_newline_at_end_of_source_file() {
    check(
        r#"
    //- lib.rs
        mod mod1;
        mod mod2;
    //- mod1.rs
        fn mod1_func() {}

        fn foo/*caret*/() {}
    //- mod2.rs
        /*target*/fn mod2_func() {}
    "#,
        r#"
    //- lib.rs
        mod mod1;
        mod mod2;
    //- mod1.rs
        fn mod1_func() {}
    //- mod2.rs
        fn mod2_func() {}

        fn foo() {}
    "#,
    );
}

#[test]
fn move_doc_comments_together_with_items() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            /// comment 1
            fn foo1/*caret*/() {}
            /// comment 2
            struct Foo2/*caret*/ {}
            /// comment 3
            impl Foo2/*caret*/ {}
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            /// comment 1
            fn foo1() {}

            /// comment 2
            struct Foo2 {}

            /// comment 3
            impl Foo2 {}
        }
    "#,
    );
}

#[test]
fn move_usual_comments_together_with_items() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            // comment 1
            fn foo1/*caret*/() {}
            // comment 2
            struct Foo2/*caret*/ {}
            // comment 3
            impl Foo2/*caret*/ {}
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            // comment 1
            fn foo1() {}

            // comment 2
            struct Foo2 {}

            // comment 3
            impl Foo2 {}
        }
    "#,
    );
}

#[test]
fn copy_usual_imports_from_old_mod() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            use crate::bar;
            use crate::bar::BarStruct;
            fn foo/*caret*/() {
                bar::bar_func();
                let _ = BarStruct {};
            }
        }
        mod mod2/*target*/ {}
        mod bar {
            pub fn bar_func() {}
            pub struct BarStruct {}
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            use crate::bar;
            use crate::bar::BarStruct;

            fn foo() {
                bar::bar_func();
                let _ = BarStruct {};
            }
        }
        mod bar {
            pub fn bar_func() {}
            pub struct BarStruct {}
        }
    "#,
    );
}

// it is idiomatic to import parent mod for functions, and directly import structs/enums
// https://doc.rust-lang.org/book/ch07-04-bringing-paths-into-scope-with-the-use-keyword.html#creating-idiomatic-use-paths
#[test]
fn add_usual_imports_for_items_in_old_mod() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            use inner::Bar4;
            fn foo/*caret*/() {
                bar1();
                let _ = Bar2 {};
                inner::bar3();
                let _ = Bar4 {};
            }
            pub mod inner {
                pub fn bar3() {}
                pub struct Bar4 {}
            }
            pub fn bar1() {}
            pub struct Bar2 {}
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            pub mod inner {
                pub fn bar3() {}
                pub struct Bar4 {}
            }
            pub fn bar1() {}
            pub struct Bar2 {}
        }
        mod mod2 {
            use crate::mod1;
            use crate::mod1::{Bar2, inner};
            use crate::mod1::inner::Bar4;

            fn foo() {
                mod1::bar1();
                let _ = Bar2 {};
                inner::bar3();
                let _ = Bar4 {};
            }
        }
    "#,
    );
}

#[test]
fn outside_reference_to_function_in_old_mod_when_move_from_crate_root() {
    check(
        r#"
    //- lib.rs
        fn foo/*caret*/() { bar(); }
        fn bar() {}
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        fn bar() {}
        mod mod2 {
            fn foo() { crate::bar(); }
        }
    "#,
    );
}

#[test]
fn copy_trait_imports_from_old_mod_method_call() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            use crate::bar::Bar;
            fn foo/*caret*/() { ().bar_func(); }
        }
        mod mod2/*target*/ {}
        mod bar {
            pub trait Bar { fn bar_func(&self) {} }
            impl Bar for () {}
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            use crate::bar::Bar;

            fn foo() { ().bar_func(); }
        }
        mod bar {
            pub trait Bar { fn bar_func(&self) {} }
            impl Bar for () {}
        }
    "#,
    );
}

#[test]
fn outside_reference_to_trait_in_old_mod_method_call() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo/*caret*/() { ().bar(); }
            pub trait Bar { fn bar(&self) {} }
            impl Bar for () {}
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            pub trait Bar { fn bar(&self) {} }
            impl Bar for () {}
        }
        mod mod2 {
            use crate::mod1::Bar;

            fn foo() { ().bar(); }
        }
    "#,
    );
}

#[test]
fn self_reference_to_trait_method_call() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo1/*caret*/() { ().foo(); }
            pub trait Foo2/*caret*/ { fn foo(&self) {} }
            impl Foo2 for ()/*caret*/ {}
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            fn foo1() { ().foo(); }

            pub trait Foo2 { fn foo(&self) {} }

            impl Foo2 for () {}
        }
    "#,
    );
}

#[test]
fn inside_reference_to_moved_trait_method_call() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            pub trait Foo/*caret*/ { fn foo(&self) {} }
            impl Foo for ()/*caret*/ {}
            fn bar() { ().foo(); }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            use crate::mod2::Foo;

            fn bar() { ().foo(); }
        }
        mod mod2 {
            pub trait Foo { fn foo(&self) {} }

            impl Foo for () {}
        }
    "#,
    );
}

#[test]
fn copy_trait_imports_from_old_mod_ufcs() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            use crate::foo::{Foo, Trait};
            fn func/*caret*/(foo: &Foo) { Foo::func(foo); }
        }
        mod mod2/*target*/ {}
        mod foo {
            pub struct Foo;
            pub trait Trait { fn func(&self) {} }
            impl Trait for Foo {}
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            use crate::foo::{Foo, Trait};

            fn func(foo: &Foo) { Foo::func(foo); }
        }
        mod foo {
            pub struct Foo;
            pub trait Trait { fn func(&self) {} }
            impl Trait for Foo {}
        }
    "#,
    );
}

#[test]
fn outside_reference_to_trait_in_old_mod_ufcs() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Foo;
            pub trait Trait { fn func(&self) {} }
            impl Trait for Foo {}
            fn func/*caret*/(foo: &Foo) { Foo::func(foo); }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Foo;
            pub trait Trait { fn func(&self) {} }
            impl Trait for Foo {}
        }
        mod mod2 {
            use crate::mod1::{Foo, Trait};

            fn func(foo: &Foo) { Foo::func(foo); }
        }
    "#,
    );
}

#[test]
fn self_reference_to_trait_ufcs() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            struct Foo/*caret*/;
            pub trait Trait/*caret*/ { fn func(&self) {} }
            impl Trait for Foo/*caret*/ {}
            fn func/*caret*/(foo: &Foo) { Foo::func(foo); }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            struct Foo;

            pub trait Trait { fn func(&self) {} }

            impl Trait for Foo {}

            fn func(foo: &Foo) { Foo::func(foo); }
        }
    "#,
    );
}

#[test]
fn inside_reference_to_moved_trait_ufcs() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            pub trait Trait/*caret*/ { fn func(&self) {} }
            pub struct Foo;
            impl Trait for Foo/*caret*/ {}
            fn func(foo: &Foo) { Foo::func(foo); }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            use crate::mod2::Trait;

            pub struct Foo;

            fn func(foo: &Foo) { Foo::func(foo); }
        }
        mod mod2 {
            use crate::mod1::Foo;

            pub trait Trait { fn func(&self) {} }

            impl Trait for Foo {}
        }
    "#,
    );
}

#[test]
fn copy_trait_imports_from_old_mod_assoc_const() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            use crate::foo::{Foo, Trait};
            fn func/*caret*/() {
                let _ = Foo::C;
            }
        }

        mod mod2/*target*/ {}

        mod foo {
            pub trait Trait { const C: i32 = 1; }
            pub struct Foo;
            impl Trait for Foo {}
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {}

        mod mod2 {
            use crate::foo::{Foo, Trait};

            fn func() {
                let _ = Foo::C;
            }
        }

        mod foo {
            pub trait Trait { const C: i32 = 1; }
            pub struct Foo;
            impl Trait for Foo {}
        }
    "#,
    );
}

#[test]
fn self_reference_to_trait_assoc_const() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            struct Foo/*caret*/;
            pub trait Trait/*caret*/ { const C: i32 = 0; }
            impl Trait for Foo/*caret*/ {}
            fn func/*caret*/() { let _ = Foo::C; }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            struct Foo;

            pub trait Trait { const C: i32 = 0; }

            impl Trait for Foo {}

            fn func() { let _ = Foo::C; }
        }
    "#,
    );
}

#[test]
fn inside_reference_to_moved_trait_assoc_const() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            pub trait Trait/*caret*/ { const C: i32 = 0; }
            pub struct Foo;
            impl Trait for Foo/*caret*/ {}
            fn func() { let _ = Foo::C; }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            use crate::mod2::Trait;

            pub struct Foo;

            fn func() { let _ = Foo::C; }
        }
        mod mod2 {
            use crate::mod1::Foo;

            pub trait Trait { const C: i32 = 0; }

            impl Trait for Foo {}
        }
    "#,
    );
}

#[test]
fn outside_references_which_starts_with_super_1() {
    check(
        r#"
    //- lib.rs
        mod inner1 {
            pub fn inner1_func() {}
            pub mod inner2 {
                pub fn inner2_func() {}
                mod mod1 {
                    fn foo/*caret*/() {
                        super::super::inner1_func();
                        super::inner2_func();
                    }
                }
            }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod inner1 {
            pub fn inner1_func() {}
            pub mod inner2 {
                pub fn inner2_func() {}
                mod mod1 {}
            }
        }
        mod mod2 {
            use crate::inner1;
            use crate::inner1::inner2;

            fn foo() {
                inner1::inner1_func();
                inner2::inner2_func();
            }
        }
    "#,
    );
}

#[test]
fn outside_references_which_starts_with_super_2() {
    check(
        r#"
    //- lib.rs
        mod inner1 {
            pub fn inner1_func() {}
            pub mod inner2 {
                pub fn inner2_func() {}
                mod mod1 {
                    fn foo1/*caret*/() {
                        use super::super::inner1_func;
                        inner1_func();

                        use super::inner2_func;
                        inner2_func();
                    }

                    fn foo2/*caret*/() {
                        use super::super::*;
                        inner1_func();

                        use super::*;
                        inner2_func();
                    }
                }
            }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod inner1 {
            pub fn inner1_func() {}
            pub mod inner2 {
                pub fn inner2_func() {}
                mod mod1 {}
            }
        }
        mod mod2 {
            fn foo1() {
                use crate::inner1::inner1_func;
                inner1_func();

                use crate::inner1::inner2::inner2_func;
                inner2_func();
            }

            fn foo2() {
                use crate::inner1::*;
                inner1_func();

                use crate::inner1::inner2::*;
                inner2_func();
            }
        }
    "#,
    );
}

#[test]
fn outside_references_to_items_in_new_mod() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo1/*caret*/() { crate::mod2::bar1(); }
            fn foo2/*caret*/() {
                use crate::mod2;
                mod2::bar1();
            }
            mod inner/*caret*/ {
                fn foo3() { crate::mod2::bar1(); }
                fn foo4() {
                    use crate::mod2;
                    mod2::bar1();
                }
            }
        }
        mod mod2/*target*/ {
            pub fn bar1() {}
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            pub fn bar1() {}

            fn foo1() { bar1(); }

            fn foo2() {
                use crate::mod2;
                bar1();
            }

            mod inner {
                fn foo3() { crate::mod2::bar1(); }
                fn foo4() {
                    use crate::mod2;
                    mod2::bar1();
                }
            }
        }
    "#,
    );
}

#[test]
fn outside_references_to_items_in_submodule_of_new_mod() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo1/*caret*/() {
                crate::mod2::inner1::bar1();
                crate::mod2::inner1::bar2();
            }
            fn foo2/*caret*/() {
                use crate::mod2::inner1;
                inner1::bar1();
                inner1::bar2();
            }
            mod inner/*caret*/ {
                fn foo3() {
                    crate::mod2::inner1::bar1();
                    crate::mod2::inner1::bar2();
                }
                fn foo4() {
                    use crate::mod2::inner1;
                    inner1::bar1();
                    inner1::bar2();
                }
            }
        }
        mod mod2/*target*/ {
            pub mod inner1 {
                pub use inner2::*;
                mod inner2 { pub fn bar2() {} }
                pub fn bar1() {}
            }
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            pub mod inner1 {
                pub use inner2::*;
                mod inner2 { pub fn bar2() {} }
                pub fn bar1() {}
            }

            fn foo1() {
                crate::mod2::inner1::bar1();
                crate::mod2::inner1::bar2();
            }

            fn foo2() {
                inner1::bar1();
                inner1::bar2();
            }

            mod inner {
                fn foo3() {
                    crate::mod2::inner1::bar1();
                    crate::mod2::inner1::bar2();
                }
                fn foo4() {
                    use crate::mod2::inner1;
                    inner1::bar1();
                    inner1::bar2();
                }
            }
        }
    "#,
    );
}

#[test]
fn outside_reference_to_static_method() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo/*caret*/() {
                Bar::func();
            }
            pub struct Bar {}
            impl Bar { pub fn func() {} }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Bar {}
            impl Bar { pub fn func() {} }
        }
        mod mod2 {
            use crate::mod1::Bar;

            fn foo() {
                Bar::func();
            }
        }
    "#,
    );
}

// @ProjectDescriptor(WithStdlibRustProjectDescriptor::class)
#[test]
fn outside_reference_to_items_from_prelude() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo/*caret*/() {
                let _ = String::new();
                let _ = Some(1);
                let _ = Vec::<i32>::new();
                let _: Vec<i32> = Vec::new();
            }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            fn foo() {
                let _ = String::new();
                let _ = Some(1);
                let _ = Vec::<i32>::new();
                let _: Vec<i32> = Vec::new();
            }
        }
    "#,
    );
}

// @ProjectDescriptor(WithStdlibRustProjectDescriptor::class)
#[test]
fn outside_references_to_macros_from_prelude() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo/*caret*/() {
                println!("foo");
                let _ = format!("{}", 1);
            }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            fn foo() {
                println!("foo");
                let _ = format!("{}", 1);
            }
        }
    "#,
    );
}

#[test]
fn outside_references_to_macro_from_other_crate() {
    check(
        r#"
    //- lib.rs
        #[macro_export]
        macro_rules! gen { () => {} }
    //- main.rs
        mod mod1 {
            use test_package::gen;
            fn foo/*caret*/() {
                gen!();
            }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        #[macro_export]
        macro_rules! gen { () => {} }
    //- main.rs
        mod mod1 {}
        mod mod2 {
            use test_package::gen;

            fn foo() {
                gen!();
            }
        }
    "#,
    );
}

// @ProjectDescriptor(WithStdlibRustProjectDescriptor::class)
#[test]
fn outside_reference_to_items_from_stdlib() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            use std::fs;
            fn foo/*caret*/() {
                let _ = fs::read_dir(".");
            }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            use std::fs;

            fn foo() {
                let _ = fs::read_dir(".");
            }
        }
    "#,
    );
}

// @ProjectDescriptor(WithStdlibRustProjectDescriptor::class)
#[test]
fn outside_reference_to_arc_from_stdlib() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            use std::sync::Arc;
            fn foo/*caret*/(_: Arc<i32>) {}
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            use std::sync::Arc;

            fn foo(_: Arc<i32>) {}
        }
    "#,
    );
}

// @ProjectDescriptor(WithStdlibRustProjectDescriptor::class)
#[test]
fn outside_reference_to_debug_trait_in_derive() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            #[derive(Debug)]
            struct Foo/*caret*/ {}
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            #[derive(Debug)]
            struct Foo {}
        }
    "#,
    );
}

#[test]
fn outside_reference_inside_println_macro() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo/*caret*/() {
                println!("{}", BAR);
            }
            pub const BAR: i32 = 0;
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            pub const BAR: i32 = 0;
        }
        mod mod2 {
            use crate::mod1::BAR;

            fn foo() {
                println!("{}", BAR);
            }
        }
    "#,
    );
}

#[test]
fn outside_references_should_add_import_for_parent_mod_when_target_mod_has_same_name_in_scope() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo/*caret*/() {
                let _ = Bar {};
            }
            pub struct Bar {}
        }
        mod mod2/*target*/ {
            struct Bar {}
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Bar {}
        }
        mod mod2 {
            use crate::mod1;

            struct Bar {}

            fn foo() {
                let _ = mod1::Bar {};
            }
        }
    "#,
    );
}

#[test]
fn self_references_1() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo1/*caret*/() { bar1(); }
            fn foo2/*caret*/() { crate::mod1::bar2(); }
            fn bar1/*caret*/() {}
            fn bar2/*caret*/() {}
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            fn foo1() { bar1(); }

            fn foo2() { bar2(); }

            fn bar1() {}

            fn bar2() {}
        }
    "#,
    );
}

#[test]
fn self_references_from_inner_mod_1() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            mod foo1/*caret*/ {
                use crate::mod1;
                fn test() { mod1::bar1(); }
            }
            mod foo2/*caret*/ {
                use crate::mod1::*;
                fn test() { bar2(); }
            }
            fn bar1/*caret*/() {}
            fn bar2/*caret*/() {}
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            mod foo1 {
                use crate::mod2;
                fn test() { mod2::bar1(); }
            }

            mod foo2 {
                use crate::mod2::bar2;

                fn test() { bar2(); }
            }

            fn bar1() {}

            fn bar2() {}
        }
    "#,
    );
}

#[test]
fn self_references_from_inner_mod_2() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            mod foo1/*caret*/ {
                use crate::mod1::Bar1;
                fn test() { let _ = Bar1 {}; }
            }
            mod foo2/*caret*/ {
                use crate::mod1::*;
                fn test() { let _ = Bar2 {}; }
            }
            struct Bar1/*caret*/ {}
            struct Bar2/*caret*/ {}
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            mod foo1 {
                use crate::mod2::Bar1;
                fn test() { let _ = Bar1 {}; }
            }

            mod foo2 {
                use crate::mod2::Bar2;

                fn test() { let _ = Bar2 {}; }
            }

            struct Bar1 {}

            struct Bar2 {}
        }
    "#,
    );
}

#[test]
fn self_references_from_inner_mod_using_super() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            mod foo/*caret*/ {
                mod test {
                    use super::*;

                    fn baz() {
                        bar();
                    }
                }
                fn bar() {}
            }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            mod foo {
                mod test {
                    use super::*;

                    fn baz() {
                        bar();
                    }
                }
                fn bar() {}
            }
        }
    "#,
    );
}

#[test]
fn self_references_to_inner_mod_absolute_path() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            mod foo1/*caret*/ {
                pub fn func() {}
            }
            fn foo2/*caret*/() { foo1::func(); }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            mod foo1 {
                pub fn func() {}
            }

            fn foo2() { foo1::func(); }
        }
    "#,
    );
}

#[test]
fn self_references_to_inner_mod_using_import() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            use foo1::func;
            mod foo1/*caret*/ {
                pub fn func() {}
            }
            fn foo2/*caret*/() { func(); }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            use foo1::func;

            pub mod foo1 {
                pub fn func() {}
            }

            fn foo2() { func(); }
        }
    "#,
    );
}

#[test]
fn inside_references_from_new_mod() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            pub mod inner1/*caret*/ {
                pub use inner2::*;
                mod inner2 { pub fn foo3() {} }
                pub fn foo2() {}
            }
            pub fn foo1/*caret*/() {}
            pub fn foo4/*caret*/() {}
        }
        mod mod2/*target*/ {
            fn bar1() {
                crate::mod1::foo1();
                crate::mod1::inner1::foo2();
                crate::mod1::inner1::foo3();
            }
            fn bar2() {
                use crate::mod1::foo4;
                foo4();
            }
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            fn bar1() {
                foo1();
                inner1::foo2();
                inner1::foo3();
            }
            fn bar2() {
                foo4();
            }

            pub mod inner1 {
                pub use inner2::*;
                mod inner2 { pub fn foo3() {} }
                pub fn foo2() {}
            }

            pub fn foo1() {}

            pub fn foo4() {}
        }
    "#,
    );
}

#[test]
fn inside_references_from_child_mod_of_new_mod() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            pub fn foo/*caret*/() {}
        }
        mod mod2/*target*/ {
            mod inner1 {
                fn test() { crate::mod1::foo(); }
            }
            mod inner2 {
                fn test() {
                    use crate::mod1;
                    mod1::foo();
                }
            }
            mod inner3 {
                fn test() {
                    use crate::mod1::*;
                    foo();
                }
            }
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            mod inner1 {
                fn test() { crate::mod2::foo(); }
            }
            mod inner2 {
                fn test() {
                    use crate::{mod1, mod2};
                    mod2::foo();
                }
            }
            mod inner3 {
                fn test() {
                    use crate::mod1::*;
                    use crate::mod2::foo;
                    foo();
                }
            }

            pub fn foo() {}
        }
    "#,
    );
}

// it is idiomatic to import parent mod for functions, and directly import structs/enums
// https://doc.rust-lang.org/book/ch07-04-bringing-paths-into-scope-with-the-use-keyword.html#creating-idiomatic-use-paths
#[test]
fn inside_references_from_old_mod() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            pub fn foo1/*caret*/() {}
            pub struct Foo2/*caret*/ {}
            pub enum Foo3/*caret*/ { V1 }
            fn bar() {
                foo1();
                let _ = Foo2 {};
                let _ = Foo3::V1;
            }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            use crate::mod2;
            use crate::mod2::{Foo2, Foo3};

            fn bar() {
                mod2::foo1();
                let _ = Foo2 {};
                let _ = Foo3::V1;
            }
        }
        mod mod2 {
            pub fn foo1() {}

            pub struct Foo2 {}

            pub enum Foo3 { V1 }
        }
    "#,
    );
}

#[test]
fn inside_references_absolute() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            pub fn foo1/*caret*/() {}
            pub struct Foo2/*caret*/ {}
        }
        mod mod2/*target*/ {}

        mod usage {
            fn test() {
                crate::mod1::foo1();
                let _ = crate::mod1::Foo2 {};
            }
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            pub fn foo1() {}

            pub struct Foo2 {}
        }

        mod usage {
            fn test() {
                crate::mod2::foo1();
                let _ = crate::mod2::Foo2 {};
            }
        }
    "#,
    );
}

#[test]
fn inside_references_starting_with_super() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            pub fn foo1/*caret*/() {}
            pub struct Foo2/*caret*/ {}

            mod usage {
                fn test() {
                    super::foo1();
                    let _ = super::Foo2 {};
                }
            }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            mod usage {
                use crate::mod2;
                use crate::mod2::Foo2;

                fn test() {
                    mod2::foo1();
                    let _ = Foo2 {};
                }
            }
        }
        mod mod2 {
            pub fn foo1() {}

            pub struct Foo2 {}
        }
    "#,
    );
}

#[test]
fn inside_references_should_add_fully_qualified_import() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            pub fn foo1/*caret*/() {}
            pub struct Foo2/*caret*/ {}
        }
        mod mod2/*target*/ {}

        mod usage {
            use crate::mod1::foo1;
            use crate::mod1::Foo2;
            fn test() {
                foo1();
                let _ = Foo2 {};
            }
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            pub fn foo1() {}

            pub struct Foo2 {}
        }

        mod usage {
            use crate::mod2::foo1;
            use crate::mod2::Foo2;
            fn test() {
                foo1();
                let _ = Foo2 {};
            }
        }
    "#,
    );
}

#[test]
fn inside_references_should_add_import_for_parent_mod() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            pub fn foo1/*caret*/() {}
            pub struct Foo2/*caret*/ {}
        }
        mod mod2/*target*/ {}

        mod usage {
            use crate::mod1;
            fn test() {
                mod1::foo1();
                let _ = mod1::Foo2 {};
            }
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            pub fn foo1() {}

            pub struct Foo2 {}
        }

        mod usage {
            use crate::mod2;
            fn test() {
                mod2::foo1();
                let _ = mod2::Foo2 {};
            }
        }
    "#,
    );
}

#[test]
fn inside_references_should_add_import_for_grandparent_mod() {
    check(
        r#"
    //- lib.rs
        mod inner1 {
            pub mod mod1 {
                pub fn foo1/*caret*/() {}
                pub struct Foo2/*caret*/ {}
            }
        }
        mod inner2 {
            pub mod mod2/*target*/ {}
        }

        mod usage {
            use crate::inner1;

            fn test() {
                inner1::mod1::foo1();
                let _ = inner1::mod1::Foo2 {};
            }
        }
    "#,
        r#"
    //- lib.rs
        mod inner1 {
            pub mod mod1 {}
        }
        mod inner2 {
            pub mod mod2 {
                pub fn foo1() {}

                pub struct Foo2 {}
            }
        }

        mod usage {
            use crate::inner2;

            fn test() {
                inner2::mod2::foo1();
                let _ = inner2::mod2::Foo2 {};
            }
        }
    "#,
    );
}

#[test]
fn inside_reference_when_parent_of_public_target_mod_reexports_item_from_target_mod() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo/*caret*/() {}
            fn bar() {
                foo();
            }
        }
        mod inner {
            // can't use this reexport for foo
            pub use mod2::bar;
            pub mod mod2/*target*/ {
                pub fn bar() {}
            }
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            use crate::inner::mod2;

            fn bar() {
                mod2::foo();
            }
        }
        mod inner {
            // can't use this reexport for foo
            pub use mod2::bar;
            pub mod mod2 {
                pub fn bar() {}

                pub fn foo() {}
            }
        }
    "#,
    );
}

#[test]
fn inside_reference_when_parent_of_private_target_mod_reexports_item_from_target_mod() {
    check_conflicts(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo/*caret*/() {}
            fn bar() {
                foo();
            }
        }
        mod inner {
            pub use mod2::bar;  // can't use this reexport for foo
            mod mod2/*target*/ {
                pub fn bar() {}
            }
        }
    "#,
    );
}

#[test]
fn absolute_outside_reference_which_should_be_changed_because_of_reexports() {
    check(
        r#"
    //- lib.rs
        mod inner1 {
            pub use bar::*;
            mod mod1 {
                fn foo/*caret*/() { crate::inner1::bar::bar_func(); }
            }
            // private
            mod bar { pub fn bar_func() {} }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod inner1 {
            pub use bar::*;
            mod mod1 {}
            // private
            mod bar { pub fn bar_func() {} }
        }
        mod mod2 {
            fn foo() { crate::inner1::bar_func(); }
        }
    "#,
    );
}

#[test]
fn outside_reference_to_reexported_item() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            pub use mod1_inner::bar;
            mod mod1_inner {
                pub fn bar() {}
            }
            fn foo/*caret*/() { mod1_inner::bar(); }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            pub use mod1_inner::bar;
            mod mod1_inner {
                pub fn bar() {}
            }
        }
        mod mod2 {
            use crate::mod1;

            fn foo() { mod1::bar(); }
        }
    "#,
    );
}

#[test]
fn inside_reference_moved_item_under_reexport_before_move() {
    check(
        r#"
    //- lib.rs
        mod inner {
            pub use mod1::*;
            // private
            mod mod1 {
                pub fn foo/*caret*/() {}
            }
            pub mod mod2/*target*/ {}
        }
        mod usage {
            fn test() { crate::inner::foo(); }
        }
    "#,
        r#"
    //- lib.rs
        mod inner {
            pub use mod1::*;
            // private
            mod mod1 {}
            pub mod mod2 {
                pub fn foo() {}
            }
        }
        mod usage {
            fn test() { crate::inner::mod2::foo(); }
        }
    "#,
    );
}

#[test]
fn inside_reference_moved_item_under_reexport_after_move() {
    check(
        r#"
    //- lib.rs
        mod inner {
            pub use mod2::*;
            pub mod mod1 {
                pub fn foo/*caret*/() {}
            }
            // private
            mod mod2/*target*/ {
                pub fn bar() {}
            }
        }
        mod usage {
            fn test() { crate::inner::mod1::foo(); }
        }
    "#,
        r#"
    //- lib.rs
        mod inner {
            pub use mod2::*;
            pub mod mod1 {}
            // private
            mod mod2 {
                pub fn bar() {}

                pub fn foo() {}
            }
        }
        mod usage {
            fn test() { crate::inner::foo(); }
        }
    "#,
    );
}

#[test]
fn inside_reference_both_source_and_target_parent_modules_under_reexport() {
    check(
        r#"
    //- lib.rs
        mod inner1 {
            pub use inner2::*;
            mod inner2 {
                pub mod mod1 {
                    pub fn foo/*caret*/() {}
                }
                pub mod mod2/*target*/ {}
            }
        }
        mod usage {
            fn test() { crate::inner1::mod1::foo(); }
        }
    "#,
        r#"
    //- lib.rs
        mod inner1 {
            pub use inner2::*;
            mod inner2 {
                pub mod mod1 {}
                pub mod mod2 {
                    pub fn foo() {}
                }
            }
        }
        mod usage {
            fn test() { crate::inner1::mod2::foo(); }
        }
    "#,
    );
}

#[test]
fn inside_reference_grandparent_module_under_reexport() {
    check(
        r#"
    //- lib.rs
        mod inner1 {
            pub use inner2::*;
            mod inner2 {  // private
                pub mod mod1 {
                    pub fn foo/*caret*/() {}
                }
                pub mod mod2/*target*/ {}
            }
        }

        fn test1() { inner1::mod1::foo(); }
        mod usages {
            fn test2() { crate::inner1::mod1::foo(); }
        }
    "#,
        r#"
    //- lib.rs
        mod inner1 {
            pub use inner2::*;
            mod inner2 {  // private
                pub mod mod1 {}
                pub mod mod2 {
                    pub fn foo() {}
                }
            }
        }

        fn test1() { inner1::mod2::foo(); }
        mod usages {
            fn test2() { crate::inner1::mod2::foo(); }
        }
    "#,
    );
}

#[test]
fn outside_references_to_generic_struct() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo/*caret*/() {
                let _ = Bar::<i32> { field: 0 };
            }
            pub struct Bar<T> { pub field: T }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            pub struct Bar<T> { pub field: T }
        }
        mod mod2 {
            use crate::mod1::Bar;

            fn foo() {
                let _ = Bar::<i32> { field: 0 };
            }
        }
    "#,
    );
}

#[test]
fn outside_references_to_generic_function() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo/*caret*/() {
                bar::<i32>();
            }
            pub fn bar<T>() {}
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            pub fn bar<T>() {}
        }
        mod mod2 {
            use crate::mod1;

            fn foo() {
                mod1::bar::<i32>();
            }
        }
    "#,
    );
}

#[test]
fn self_references_to_generic_function() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo1<T>/*caret*/() {}
            fn foo2/*caret*/() {
                foo1::<i32>();
            }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            fn foo1<T>() {}

            fn foo2() {
                foo1::<i32>();
            }
        }
    "#,
    );
}

#[test]
fn inside_references_to_generic_function() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            pub fn foo<T>/*caret*/() {}
        }
        mod mod2/*target*/ {}
        fn main() {
            mod1::foo::<i32>();
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            pub fn foo<T>() {}
        }
        fn main() {
            mod2::foo::<i32>();
        }
    "#,
    );
}

#[test]
fn inside_references_to_generic_function_parametrized_by_generic_struct() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            pub fn foo<T>/*caret*/() {}
            pub struct Foo<T>/*caret*/ {}
        }
        mod mod2/*target*/ {}
        fn main() {
            mod1::foo::<mod1::Foo<i32>>();
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            pub fn foo<T>() {}

            pub struct Foo<T> {}
        }
        fn main() {
            mod2::foo::<mod2::Foo<i32>>();
        }
    "#,
    );
}

#[test]
fn inside_references_from_new_mod_in_use_group() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            pub fn foo1/*caret*/() {}
            pub fn foo2/*caret*/() {}
        }
        mod mod2/*target*/ {
            use crate::mod1::{foo1, foo2};
            fn bar() {
                foo1();
                foo2();
            }
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            fn bar() {
                foo1();
                foo2();
            }

            pub fn foo1() {}

            pub fn foo2() {}
        }
    "#,
    );
}

#[test]
fn inside_references_from_use_group_1() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            pub fn foo1/*caret*/() {}
            pub fn foo2/*caret*/() {}
            pub fn bar() {}
        }
        mod mod2/*target*/ {}
        mod usage {
            use crate::mod1::{foo1, foo2, bar};

            fn foo() {
                foo1();
                foo2();
                bar();
            }
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            pub fn bar() {}
        }
        mod mod2 {
            pub fn foo1() {}

            pub fn foo2() {}
        }
        mod usage {
            use crate::mod1::bar;
            use crate::mod2::{foo1, foo2};

            fn foo() {
                foo1();
                foo2();
                bar();
            }
        }
    "#,
    );
}

#[test]
fn inside_references_from_use_group_2() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            pub mod foo1/*caret*/ {
                pub fn foo1_func() {}
                pub mod foo1_inner {
                    pub fn foo1_inner_func() {}
                }
            }
            pub mod foo2/*caret*/ {
                pub fn foo2_func() {}
            }
        }
        mod mod2/*target*/ {}
        mod usage1 {
            use crate::mod1::{
                foo1::{foo1_func, foo1_inner::foo1_inner_func},
                foo2::foo2_func,
            };

            fn foo() {
                foo1_func();
                foo1_inner_func();
                foo2_func();
            }
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            pub mod foo1 {
                pub fn foo1_func() {}
                pub mod foo1_inner {
                    pub fn foo1_inner_func() {}
                }
            }

            pub mod foo2 {
                pub fn foo2_func() {}
            }
        }
        mod usage1 {
            use crate::mod2::foo1::{foo1_func, foo1_inner::foo1_inner_func};
            use crate::mod2::foo2::foo2_func;

            fn foo() {
                foo1_func();
                foo1_inner_func();
                foo2_func();
            }
        }
    "#,
    );
}

// todo grouping use items with same attributes and visibility
#[test]
fn inside_references_from_use_group_with_attributes_and_visibility() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            pub fn foo1/*caret*/() {}
            pub fn foo2/*caret*/() {}
            pub fn bar() {}
        }
        mod mod2/*target*/ {}
        mod usage {
            #[attr]
            pub use crate::mod1::{foo1, foo2, bar};
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            pub fn bar() {}
        }
        mod mod2 {
            pub fn foo1() {}

            pub fn foo2() {}
        }
        mod usage {
            #[attr]
            pub use crate::mod1::bar;
            #[attr]
            pub use crate::mod2::foo1;
            #[attr]
            pub use crate::mod2::foo2;
        }
    "#,
    );
}

#[test]
fn outside_reference_to_enum_variant_in_old_mod() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            use Bar::*;
            pub enum Bar { Bar1, Bar2 }
            fn foo/*caret*/() {
                let _ = Bar1;
            }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            use Bar::*;
            pub enum Bar { Bar1, Bar2 }
        }
        mod mod2 {
            use crate::mod1::Bar::Bar1;

            fn foo() {
                let _ = Bar1;
            }
        }
    "#,
    );
}

#[test]
fn outside_reference_to_enum_variant_in_other_mod() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            use crate::bar::Bar::*;
            fn foo/*caret*/() {
                let _ = Bar1;
            }
        }
        mod mod2/*target*/ {}
        mod bar {
            pub enum Bar { Bar1, Bar2 }
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            use crate::bar::Bar::*;
        }
        mod mod2 {
            use crate::bar::Bar::Bar1;

            fn foo() {
                let _ = Bar1;
            }
        }
        mod bar {
            pub enum Bar { Bar1, Bar2 }
        }
    "#,
    );
}

#[test]
fn outside_reference_to_enum_variant_in_match() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            use Bar::*;
            pub enum Bar { Bar1, Bar2 }
            fn foo/*caret*/(bar: Bar) {
                match bar {
                    Bar1 | Bar2 => ()
                }
            }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            use Bar::*;
            pub enum Bar { Bar1, Bar2 }
        }
        mod mod2 {
            use crate::mod1::Bar;
            use crate::mod1::Bar::{Bar1, Bar2};

            fn foo(bar: Bar) {
                match bar {
                    Bar1 | Bar2 => ()
                }
            }
        }
    "#,
    );
}

#[test]
fn move_to_other_crate_simple() {
    check(
        r#"
    //- main.rs
        mod mod1 {
            fn foo/*caret*/() {}
        }
    //- lib.rs
        mod mod2/*target*/ {}
    "#,
        r#"
    //- main.rs
        mod mod1 {}
    //- lib.rs
        mod mod2 {
            fn foo() {}
        }
    "#,
    );
}

#[test]
fn move_to_other_crate_1() {
    check(
        r#"
    //- main.rs
        mod mod1 {
            pub fn foo/*caret*/() {}
            fn bar() {
                foo();
            }
        }
    //- lib.rs
        pub mod mod2/*target*/ {}
    "#,
        r#"
    //- main.rs
        mod mod1 {
            use test_package::mod2;

            fn bar() {
                mod2::foo();
            }
        }
    //- lib.rs
        pub mod mod2 {
            pub fn foo() {}
        }
    "#,
    );
}

#[test]
fn move_to_other_crate_2() {
    check(
        r#"
    //- lib.rs
        pub mod mod1 {
            fn foo/*caret*/() {
                bar();
            }
            pub fn bar() {}
        }
    //- main.rs
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        pub mod mod1 {
            pub fn bar() {}
        }
    //- main.rs
        mod mod2 {
            use test_package::mod1;

            fn foo() {
                mod1::bar();
            }
        }
    "#,
    );
}

#[test]
fn absolute_reference_to_library_crate_when_move_from_library_to_binary() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo/*caret*/() {
                crate::bar();
            }
        }
        pub fn bar() {}
    //- main.rs
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        pub fn bar() {}
    //- main.rs
        mod mod2 {
            fn foo() {
                test_package::bar();
            }
        }
    "#,
    );
}

#[test]
fn absolute_reference_to_library_crate_when_move_from_binary_to_library() {
    check(
        r#"
    //- main.rs
        mod mod1 {
            fn foo/*caret*/() {
                test_package::bar();
            }
        }
    //- lib.rs
        mod mod2/*target*/ {}
        pub fn bar() {}
    "#,
        r#"
    //- main.rs
        mod mod1 {}
    //- lib.rs
        mod mod2 {
            fn foo() {
                crate::bar();
            }
        }
        pub fn bar() {}
    "#,
    );
}

#[test]
fn absolute_reference_to_binary_crate_when_move_from_binary_to_library() {
    check_conflicts(
        r#"
    //- main.rs
        mod mod1 {
            fn foo/*caret*/() {
                crate::bar();
            }
        }
        pub fn bar() {}
    //- lib.rs
        mod mod2/*target*/ {}
    "#,
    );
}

#[test]
fn outside_references_with_import_alias() {
    check(
        r#"
    //- lib.rs
        mod foo {
            pub struct Foo {}
        }
        mod mod1 {
            use crate::foo::Foo as Bar;
            pub fn func/*caret*/(foo: Bar) {}
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod foo {
            pub struct Foo {}
        }
        mod mod1 {}
        mod mod2 {
            use crate::foo::Foo as Bar;

            pub fn func(foo: Bar) {}
        }
    "#,
    );
}

#[test]
fn self_references_with_import_alias() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            mod inner1/*caret*/ {
                pub struct Foo;
            }
            mod inner2/*caret*/ {
                use crate::mod1::inner1::Foo as Bar;
                fn test(bar: Bar) {}
            }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            mod inner1 {
                pub struct Foo;
            }

            mod inner2 {
                use crate::mod2::inner1::Foo as Bar;
                fn test(bar: Bar) {}
            }
        }
    "#,
    );
}

#[test]
fn inside_references_with_import_alias() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            pub fn foo/*caret*/() {}
        }
        mod mod2/*target*/ {}
        mod usage {
            use crate::mod1::foo as bar;
            fn test() {
                bar();
            }
        }
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
        mod mod2 {
            pub fn foo() {}
        }
        mod usage {
            use crate::mod2::foo as bar;
            fn test() {
                bar();
            }
        }
    "#,
    );
}

#[test]
fn don_t_reorder_use_items() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            mod inner {}
            use aaa;
            fn foo/*caret*/() {}
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            mod inner {}
            use aaa;
        }
        mod mod2 {
            fn foo() {}
        }
    "#,
    );
}

#[test]
fn insert_import_at_correct_location() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            use crate::mod1::A;
            use crate::mod3::C;
            fn foo/*caret*/() {}
            fn bar() {
                foo();
            }
        }
        mod mod2/*target*/ {}
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            use crate::mod1::A;
            use crate::mod2;
            use crate::mod3::C;

            fn bar() {
                mod2::foo();
            }
        }
        mod mod2 {
            pub fn foo() {}
        }
    "#,
    );
}

#[test]
fn move_create_file_1() {
    check_create_file(
        "foo.rs",
        r#"
    //- lib.rs
        fn func/*caret*/() {}
    "#,
        r#"
    //- lib.rs
        mod foo;
    //- foo.rs
        fn func() {}
    "#,
    );
}

#[test]
fn move_create_file_2() {
    check_create_file(
        "foo/mod.rs",
        r#"
    //- lib.rs
        fn func/*caret*/() {}
    "#,
        r#"
    //- lib.rs
        mod foo;
    //- foo/mod.rs
        fn func() {}
    "#,
    );
}

#[test]
fn move_create_file_3() {
    check_create_file(
        "inner/foo.rs",
        r#"
    //- lib.rs
        mod inner;
        fn func/*caret*/() {}
    //- inner.rs
    "#,
        r#"
    //- lib.rs
        mod inner;
    //- inner.rs
        mod foo;
    //- inner/foo.rs
        fn func() {}
    "#,
    );
}

#[test]
fn move_create_file_4() {
    check_create_file(
        "inner/foo/mod.rs",
        r#"
    //- lib.rs
        mod inner;
        fn func/*caret*/() {}
    //- inner.rs
    "#,
        r#"
    //- lib.rs
        mod inner;
    //- inner.rs
        mod foo;
    //- inner/foo/mod.rs
        fn func() {}
    "#,
    );
}

#[test]
fn don_t_add_mod_decl_when_created_file_is_crate_root() {
    check_create_file(
        "lib.rs",
        r#"
    //- main.rs
        fn main() {
            func();
        }
        fn func/*caret*/() {}
    "#,
        r#"
    //- main.rs
        fn main() {
            test_package::func();
        }
    //- lib.rs
        pub fn func() {}
    "#,
    );
}

#[test]
fn selection_cursor_before_item() {
    check(
        r#"
    //- lib.rs
        /*caret*/fn foo() {}
    //- main.rs
        /*target*/
    "#,
        r#"
    //- lib.rs
    //- main.rs
        fn foo() {}
    "#,
    );
}

#[test]
fn selection_cursor_inside_item() {
    check(
        r#"
    //- lib.rs
        fn foo/*caret*/() {}
    //- main.rs
        /*target*/
    "#,
        r#"
    //- lib.rs
    //- main.rs
        fn foo() {}
    "#,
    );
}

#[test]
fn selection_cursor_after_item() {
    check(
        r#"
    //- lib.rs
        fn foo() {}/*caret*/
        fn bar() {}
    //- main.rs
        /*target*/
    "#,
        r#"
    //- lib.rs
        fn bar() {}
    //- main.rs
        fn foo() {}
    "#,
    );
}

#[test]
fn selection_selected_start_of_item() {
    check(
        r#"
    //- lib.rs
        <selection>f</selection>n foo() {}
    //- main.rs
        /*target*/
    "#,
        r#"
    //- lib.rs
    //- main.rs
        fn foo() {}
    "#,
    );
}

#[test]
fn selection_selected_middle_of_item() {
    check(
        r#"
    //- lib.rs
        fn <selection>f</selection>oo() {}
    //- main.rs
        /*target*/
    "#,
        r#"
    //- lib.rs
    //- main.rs
        fn foo() {}
    "#,
    );
}

#[test]
fn selection_selected_end_of_item() {
    check(
        r#"
    //- lib.rs
        fn foo() {<selection>}</selection>
    //- main.rs
        /*target*/
    "#,
        r#"
    //- lib.rs
    //- main.rs
        fn foo() {}
    "#,
    );
}

#[test]
fn selection_selected_two_items() {
    check(
        r#"
    //- lib.rs
        fn foo1() {}
        <selection>fn foo2() {}
        fn foo3() {}</selection>
        fn foo4() {}
    //- main.rs
        /*target*/
    "#,
        r#"
    //- lib.rs
        fn foo1() {}

        fn foo4() {}
    //- main.rs
        fn foo2() {}

        fn foo3() {}
    "#,
    );
}

#[test]
fn selection_selected_two_items_at_end_of_file() {
    check(
        r#"
    //- lib.rs
        fn foo1() {}
        <selection>fn foo2() {}
        fn foo3() {}</selection>
    //- main.rs
        /*target*/
    "#,
        r#"
    //- lib.rs
        fn foo1() {}
    //- main.rs
        fn foo2() {}

        fn foo3() {}
    "#,
    );
}

#[test]
fn selection_selected_two_items_partially() {
    check(
        r#"
    //- lib.rs
        fn foo1() {}
        fn foo2<selection>() {}
        fn foo3()</selection> {}
        fn foo4() {}
    //- main.rs
        /*target*/
    "#,
        r#"
    //- lib.rs
        fn foo1() {}

        fn foo4() {}
    //- main.rs
        fn foo2() {}

        fn foo3() {}
    "#,
    );
}

#[test]
fn selection_selected_two_items_with_surrounding_whitespace() {
    check(
        r#"
    //- lib.rs
        <selection>
        fn foo1() {}
        fn foo2() {}
        </selection>
    //- main.rs
        /*target*/
    "#,
        r#"
    //- lib.rs
    //- main.rs
        fn foo1() {}

        fn foo2() {}
    "#,
    );
}

#[test]
fn selection_selected_two_items_with_file_attribute() {
    check(
        r#"
    //- lib.rs
        <selection>#![attr]
        fn foo1() {}
        fn foo2() {}</selection>
    //- main.rs
        /*target*/
    "#,
        r#"
    //- lib.rs
        #![attr]
    //- main.rs
        fn foo1() {}

        fn foo2() {}
    "#,
    );
}

#[test]
fn selection_selected_two_items_inside_inline_mod_1() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            <selection>fn foo1() {}
            fn foo2() {}</selection>
        }
    //- main.rs
        /*target*/
    "#,
        r#"
    //- lib.rs
        mod mod1 {}
    //- main.rs
        fn foo1() {}

        fn foo2() {}
    "#,
    );
}

#[test]
fn selection_selected_two_items_inside_inline_mod_2() {
    check(
        r#"
    //- lib.rs
        mod mod1 {
            fn foo1() {}
            <selection>fn foo2() {}
            fn foo3() {}</selection>
            fn foo4() {}
        }
    //- main.rs
        /*target*/
    "#,
        r#"
    //- lib.rs
        mod mod1 {
            fn foo1() {}

            fn foo4() {}
        }
    //- main.rs
        fn foo2() {}

        fn foo3() {}
    "#,
    );
}

#[test]
fn selection_selected_three_items() {
    check(
        r#"
    //- lib.rs
        fn foo1() {}
        <selection>fn foo2() {}
        fn foo3() {}
        fn foo4() {}</selection>
        fn foo5() {}
    //- main.rs
        /*target*/
    "#,
        r#"
    //- lib.rs
        fn foo1() {}

        fn foo5() {}
    //- main.rs
        fn foo2() {}

        fn foo3() {}

        fn foo4() {}
    "#,
    );
}

#[test]
fn selection_selected_three_items_partially() {
    check(
        r#"
    //- lib.rs
        fn foo1() {}
        fn foo2<selection>() {}
        fn foo3() {}
        fn foo4()</selection> {}
        fn foo5() {}
    //- main.rs
        /*target*/
    "#,
        r#"
    //- lib.rs
        fn foo1() {}

        fn foo5() {}
    //- main.rs
        fn foo2() {}

        fn foo3() {}

        fn foo4() {}
    "#,
    );
}

#[test]
fn selection_selected_empty_inline_mod() {
    check(
        r#"
    //- lib.rs
        <selection>mod foo {}</selection>
    //- main.rs
        /*target*/
    "#,
        r#"
    //- lib.rs
    //- main.rs
        mod foo {}
    "#,
    );
}

#[test]
fn selection_selected_non_empty_inline_mod() {
    check(
        r#"
    //- lib.rs
        <selection>mod foo { fn func() {} }</selection>
    //- main.rs
        /*target*/
    "#,
        r#"
    //- lib.rs
    //- main.rs
        mod foo { fn func() {} }
    "#,
    );
}
