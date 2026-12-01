use super::{complete_page, with_page};
use crate::{IntoElement, div};
use anyhow::{Result, bail};
use std::rc::Rc;

#[test]
fn nested_entries_restore_their_own_arguments_and_results() -> Result<()> {
    let page = with_page("outer", Box::new(String::from("root")), || {
        complete_page("outer", |label: String| {
            assert_eq!(label, "root");
            let inner = with_page("inner", Box::new(7_u32), || {
                complete_page("outer", |_: String| {
                    panic!("an entry cannot take another page's arguments")
                });
                complete_page("inner", |count: u32| {
                    assert_eq!(count, 7);
                    div().into_element()
                });
                Ok(())
            })
            .expect("nested page");
            div().child(inner).into_element()
        });
        Ok(())
    })?;
    crate::Ui::new().mount(crate::component(|_| page))?;
    Ok(())
}

#[test]
fn failed_invocation_releases_owned_arguments_before_retry() -> Result<()> {
    let input = Rc::new(String::from("page input"));
    let failed = with_page("page", Box::new(input.clone()), || bail!("entry failed"));
    assert!(failed.is_err());
    assert_eq!(Rc::strong_count(&input), 1);
    with_page("page", Box::new(input), || {
        complete_page("page", |label: Rc<String>| {
            assert_eq!(label.as_str(), "page input");
            div().into_element()
        });
        Ok(())
    })?;
    Ok(())
}
