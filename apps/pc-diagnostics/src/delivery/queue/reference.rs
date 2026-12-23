//! После перезапуска можно спросить состояние, не пересылая отчёт.
//! Ссылка не подтверждает доставку. Решение узнаём только после сверки хоста.
use super::*;
use crate::delivery::{Receipt, ReceiptStatus};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    id: Uuid,
    checksum: String,
}

impl PendingSend {
    fn reference_path(&self) -> Result<PathBuf, QueueError> {
        let key = self.snapshot.key;
        Ok(record_path(&self.snapshot)?.with_file_name(format!(
            ".mwdiag-{}-r{}.receipt.json",
            key.report_id, key.revision
        )))
    }

    fn checksum(&self, id: Uuid) -> Result<String, QueueError> {
        let mut digest = Sha256::new();
        digest.update(id.as_bytes());
        digest.update(Record::from_item(self)?);
        Ok(hex(&digest.finalize()))
    }

    pub(crate) fn for_status(&self, id: Uuid) -> Receipt {
        Receipt {
            id,
            key: self.snapshot.key,
            sha256: self.snapshot.sha256,
            address: self.target.workshop.address,
            target_order: self.target.target_order.clone(),
            stage: self.stage,
            status: ReceiptStatus::PendingReview,
        }
    }

    /// Проверка имени, идентификатора, привязки и суммы. Значение id
    /// используется только в запросе на явно выбранный адрес.
    pub fn reference(&self) -> Result<Option<Uuid>, QueueError> {
        let path = self.reference_path()?;
        let _dir = validated_directory(&path)?;
        let file = match local_file(&path) {
            Ok(file) => file,
            Err(e) if missing(&e) => return Ok(None),
            Err(e) => return Err(e),
        };
        let mut bytes = Vec::new();
        file.take(513).read_to_end(&mut bytes)?;
        if bytes.len() > 512 {
            return Err(QueueError::InvalidRecord);
        }
        let record: Reference =
            serde_json::from_slice(&bytes).map_err(|_| QueueError::InvalidRecord)?;
        if !self.for_status(record.id).proof().valid()
            || record.checksum != self.checksum(record.id)?
        {
            return Err(QueueError::InvalidRecord);
        }
        Ok(Some(record.id))
    }

    /// Запись очереди сохраняет прежний формат, чужой файл не заменяем.
    pub fn save_reference(&self, receipt: &Receipt) -> Result<(), QueueError> {
        let path = self.reference_path()?;
        let _dir = validated_directory(&path)?;
        let mut expected = self.for_status(receipt.id);
        expected.status = receipt.status;
        if expected != *receipt || !receipt.proof().valid() {
            return Err(QueueError::InvalidRecord);
        }
        self.read_verified()?;
        if self.reference()?.is_none() {
            let bytes = serde_json::to_vec(&Reference {
                id: receipt.id,
                checksum: self.checksum(receipt.id)?,
            })
            .map_err(|_| QueueError::InvalidRecord)?;
            let temp = store::stage(path.parent().ok_or(QueueError::UnsafePath)?, &bytes)?;
            if let Err(e) = temp.persist_noclobber(&path)
                && e.error.kind() != ErrorKind::AlreadyExists
            {
                return Err(QueueError::Uncertain);
            }
        }
        if self.reference()? != Some(receipt.id) {
            return Err(QueueError::InvalidRecord);
        }
        Ok(())
    }
}
