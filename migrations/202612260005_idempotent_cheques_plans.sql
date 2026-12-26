ALTER TABLE cheques ADD COLUMN client_uuid UUID;
ALTER TABLE installment_plans ADD COLUMN client_uuid UUID;
CREATE UNIQUE INDEX cheques_client_uuid_key
    ON cheques (company_id, client_uuid) WHERE client_uuid IS NOT NULL;
CREATE UNIQUE INDEX installment_plans_client_uuid_key
    ON installment_plans (company_id, client_uuid) WHERE client_uuid IS NOT NULL;
