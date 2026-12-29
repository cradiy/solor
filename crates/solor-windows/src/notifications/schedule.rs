use std::time::Duration;

use anyhow::{Context, Result, ensure};
use jiff::Timestamp;
use solor::platform::Notification;
use windows::{
    Data::Xml::Dom::XmlDocument,
    Foundation::{DateTime, IReference, PropertyValue},
    UI::Notifications::{ScheduledToastNotification, ToastNotification, ToastNotificationManager},
    core::{HSTRING, Interface, h},
};

use super::{NotificationCenter, native_group, xml};

// WinRT counts 100 ns ticks since 1601-01-01 UTC.
const UNIX_EPOCH_TICKS: i128 = 116_444_736_000_000_000;

impl NotificationCenter {
    /// Schedules one delivery, replacing a pending reminder with the same ID.
    /// Progress is fixed at scheduling time.
    pub async fn schedule(&self, note: Notification, at: Timestamp) -> Result<()> {
        self.validate(&note)?;
        let content = xml(&note, self.service.icon.as_deref(), false);
        self.schedule_xml_with(&note.id, &content, at, |toast| {
            if let Some(lifetime) = note.expires_after {
                toast.SetExpirationTime(&expiration(at, lifetime)?)?;
            }
            Ok(())
        })
        .await
    }

    /// Schedules self-contained toast XML with the same activation routing as [Self::show_xml].
    pub async fn schedule_xml(&self, id: &str, xml: &str, at: Timestamp) -> Result<()> {
        self.schedule_xml_with(id, xml, at, |_| Ok(())).await
    }

    /// Configures the scheduled toast before submission. Solor owns the native
    /// ID, tag, group and app activation arguments.
    pub async fn schedule_xml_with(
        &self,
        id: &str,
        xml: &str,
        at: Timestamp,
        configure: impl FnOnce(&ScheduledToastNotification) -> Result<()>,
    ) -> Result<()> {
        ensure!(
            at > Timestamp::now(),
            "notification delivery time must be in the future"
        );
        let (document, instance) = self.document(id, xml)?;
        let toast =
            ScheduledToastNotification::CreateScheduledToastNotification(&document, datetime(at)?)?;
        configure(&toast)?;
        let (tag, group) = self.identity(id);
        toast.SetTag(&tag)?;
        toast.SetGroup(&group)?;
        toast.SetId(&HSTRING::from(&instance.simple().to_string()[..8]))?;
        if self.setting()?.is_none() {
            self.initialize_schedule()?;
        }
        let previous = self.pending(Some(&tag), &group)?;
        let notifier = self.windows_notifier();
        // Windows can queue multiple deliveries with the same tag and group.
        // Keep the old reminder until Windows accepts its replacement.
        notifier
            .AddToSchedule(&toast)
            .context("schedule Windows notification")?;
        for old in previous {
            if let Err(error) = notifier.RemoveFromSchedule(&old) {
                notifier
                    .RemoveFromSchedule(&toast)
                    .context("roll back Windows notification schedule")?;
                return Err(error).context("replace scheduled Windows notification");
            }
        }
        Ok(())
    }

    /// Reads the next delivery time for this ID from the Windows schedule, even
    /// after restarting the app. Delivered notifications leave the schedule.
    pub async fn scheduled_at(&self, id: &str) -> Result<Option<Timestamp>> {
        let (tag, group) = self.identity(id);
        let mut next: Option<Timestamp> = None;
        for toast in self.pending(Some(&tag), &group)? {
            let ticks = i128::from(toast.DeliveryTime()?.UniversalTime);
            let at = Timestamp::from_nanosecond((ticks - UNIX_EPOCH_TICKS) * 100)?;
            next = Some(next.map_or(at, |previous| previous.min(at)));
        }
        Ok(next)
    }

    /// Cancels pending delivery without withdrawing a visible notification.
    /// Returns false if no delivery was pending for this ID.
    pub async fn cancel_scheduled(&self, id: &str) -> Result<bool> {
        let (tag, group) = self.identity(id);
        Ok(self.cancel_pending(Some(&tag), &group)? != 0)
    }

    /// Cancels future deliveries in this named group and returns the number removed.
    pub async fn cancel_all_scheduled(&self) -> Result<usize> {
        self.cancel_pending(None, &native_group(self.named_group()?))
    }

    fn cancel_pending(&self, tag: Option<&HSTRING>, group: &HSTRING) -> Result<usize> {
        let pending = self.pending(tag, group)?;
        for toast in &pending {
            self.windows_notifier().RemoveFromSchedule(toast)?;
        }
        Ok(pending.len())
    }

    fn pending(
        &self,
        tag: Option<&HSTRING>,
        group: &HSTRING,
    ) -> Result<Vec<ScheduledToastNotification>> {
        let pending = self.windows_notifier().GetScheduledToastNotifications()?;
        let mut matches = Vec::new();
        for index in 0..pending.Size()? {
            let toast = pending.GetAt(index)?;
            if &toast.Group()? != group {
                continue;
            }
            if let Some(tag) = tag
                && &toast.Tag()? != tag
            {
                continue;
            }
            matches.push(toast);
        }
        Ok(matches)
    }

    // An unpackaged app's first toast creates the Windows identity used for scheduled delivery.
    fn initialize_schedule(&self) -> Result<()> {
        let doc = XmlDocument::new()?;
        doc.LoadXml(h!(
            r#"<toast><visual><binding template="ToastGeneric"><text>Reminder</text></binding></visual><audio silent="true"/></toast>"#
        ))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        let tag = h!("solor-init");
        let group = h!("solor-schedule");
        toast.SetTag(tag)?;
        toast.SetGroup(group)?;
        toast.SetSuppressPopup(true)?;
        toast.SetExpirationTime(&expiration(Timestamp::now(), Duration::from_secs(15))?)?;
        self.windows_notifier().Show(&toast)?;
        ToastNotificationManager::History()?.RemoveGroupedTagWithId(
            tag,
            group,
            &self.service.app_id,
        )?;
        Ok(())
    }
}

pub(super) fn expiration(at: Timestamp, lifetime: Duration) -> Result<IReference<DateTime>> {
    let expiry = datetime(at.checked_add(lifetime)?)?;
    Ok(PropertyValue::CreateDateTime(expiry)?.cast()?)
}

fn datetime(at: Timestamp) -> Result<DateTime> {
    Ok(DateTime {
        UniversalTime: (UNIX_EPOCH_TICKS + at.as_nanosecond() / 100).try_into()?,
    })
}
