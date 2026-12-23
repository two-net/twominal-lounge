ALTER TABLE "messages" ADD COLUMN "read_at" TIMESTAMPTZ(6);
CREATE INDEX "index_messages_by_recipient_id" ON "messages" ("recipient_id");
