# SheepDesk — Database Schema

**Format:** DBML  
**Database:** PostgreSQL 16 + pgvector  
**Last updated:** 2026-05-23

> **Required extensions**
> ```sql
> CREATE EXTENSION IF NOT EXISTS vector;
> CREATE EXTENSION IF NOT EXISTS unaccent;
> CREATE EXTENSION IF NOT EXISTS pg_trgm;
> ```

> **Multi-tenancy note:** Every tenant-owned table carries a `company_id` foreign key. All queries, policies, and background jobs must scope by `company_id`. Vector searches must also filter by `company_id` before similarity ranking.

> **Spatie Laravel Permission note:** Role assignment is modelled below via the `roles` lookup table and the `company_user` pivot. In the application layer, Spatie Laravel Permission (with the teams feature) enforces gates and policies using these same records.

---

## 1. Lookup Tables

All categorical/enumerable fields use dedicated lookup tables instead of enum columns. These tables are seeded on deploy and managed only through migrations.

```dbml
Table roles {
  id bigint [pk, increment]
  name varchar(255) [not null, unique]
  slug varchar(255) [not null, unique]
  description text [null]
  created_at timestamp
  updated_at timestamp

  Note: 'Values: owner, admin, supervisor, agent, viewer'
}

Table ticket_statuses {
  id bigint [pk, increment]
  name varchar(255) [not null, unique]
  slug varchar(255) [not null, unique]
  created_at timestamp
  updated_at timestamp

  Note: 'Values: open, in_progress, waiting_customer, waiting_internal, resolved, closed'
}

Table ticket_priorities {
  id bigint [pk, increment]
  name varchar(255) [not null, unique]
  slug varchar(255) [not null, unique]
  created_at timestamp
  updated_at timestamp

  Note: 'Values: low, medium, high, critical'
}

Table ticket_sentiments {
  id bigint [pk, increment]
  name varchar(255) [not null, unique]
  slug varchar(255) [not null, unique]
  created_at timestamp
  updated_at timestamp

  Note: 'Values: positive, neutral, negative, angry, urgent, churn_risk'
}

Table ticket_sources {
  id bigint [pk, increment]
  name varchar(255) [not null, unique]
  slug varchar(255) [not null, unique]
  created_at timestamp
  updated_at timestamp

  Note: 'Values: widget, manual (email and api reserved for post-MVP)'
}

Table message_types {
  id bigint [pk, increment]
  name varchar(255) [not null, unique]
  slug varchar(255) [not null, unique]
  created_at timestamp
  updated_at timestamp

  Note: 'Values: customer, agent, ai, system, internal_note'
}

Table streaming_statuses {
  id bigint [pk, increment]
  name varchar(255) [not null, unique]
  slug varchar(255) [not null, unique]
  created_at timestamp
  updated_at timestamp

  Note: 'Values: pending, streaming, completed, failed'
}

Table ai_modes {
  id bigint [pk, increment]
  name varchar(255) [not null, unique]
  slug varchar(255) [not null, unique]
  description text [null]
  created_at timestamp
  updated_at timestamp

  Note: 'Values: suggestions_only, auto_reply, hybrid'
}

Table ai_interaction_types {
  id bigint [pk, increment]
  name varchar(255) [not null, unique]
  slug varchar(255) [not null, unique]
  created_at timestamp
  updated_at timestamp

  Note: 'Values: suggested_reply, auto_reply, ticket_summary, sentiment_analysis, priority_analysis, intent_detection, rag_answer, embedding_generation, document_chunking, similar_ticket_search'
}

Table document_statuses {
  id bigint [pk, increment]
  name varchar(255) [not null, unique]
  slug varchar(255) [not null, unique]
  created_at timestamp
  updated_at timestamp

  Note: 'Values: pending, processing, processed, processing_failed'
}

Table article_statuses {
  id bigint [pk, increment]
  name varchar(255) [not null, unique]
  slug varchar(255) [not null, unique]
  created_at timestamp
  updated_at timestamp

  Note: 'Values: draft, published, archived'
}

Table knowledge_visibilities {
  id bigint [pk, increment]
  name varchar(255) [not null, unique]
  slug varchar(255) [not null, unique]
  created_at timestamp
  updated_at timestamp

  Note: 'Values: public, internal, ai_only, archived. Controls which RAG context is returned per request type.'
}

Table knowledge_source_types {
  id bigint [pk, increment]
  name varchar(255) [not null, unique]
  slug varchar(255) [not null, unique]
  created_at timestamp
  updated_at timestamp

  Note: 'Values: knowledge_article, knowledge_document, resolved_ticket'
}

Table usage_metric_types {
  id bigint [pk, increment]
  name varchar(255) [not null, unique]
  slug varchar(255) [not null, unique]
  created_at timestamp
  updated_at timestamp

  Note: 'Values: tickets_created, messages_sent, ai_requests, ai_input_tokens, ai_output_tokens, embedding_tokens, auto_replies, suggested_replies, documents_processed, storage_mb_used'
}
```

---

## 2. Plans

```dbml
Table plans {
  id bigint [pk, increment]
  name varchar(255) [not null]
  slug varchar(255) [not null, unique]
  max_agents int [not null]
  max_tickets_per_month int [null, note: 'null = unlimited']
  max_ai_actions_per_month int [null, note: 'null = unlimited']
  max_knowledge_articles int [null, note: 'null = unlimited']
  max_document_storage_mb int [null, note: 'null = not allowed']
  allows_document_upload boolean [not null, default: false]
  allows_auto_replies boolean [not null, default: false]
  allows_similar_tickets boolean [not null, default: false]
  allows_advanced_reports boolean [not null, default: false]
  allows_api_access boolean [not null, default: false]
  is_active boolean [not null, default: true]
  created_at timestamp
  updated_at timestamp

  Note: 'Values: free, starter, pro, business. Billing is simulated for MVP.'
}
```

---

## 3. Companies & Users

```dbml
Table companies {
  id bigint [pk, increment]
  plan_id bigint [not null, ref: > plans.id]
  name varchar(255) [not null]
  slug varchar(255) [not null, unique]
  public_key varchar(255) [not null, unique, note: 'Used by the embeddable widget to identify the tenant']
  logo_path varchar(255) [null]
  primary_color varchar(7) [null, note: 'Hex color code, e.g. #3B82F6']
  timezone varchar(255) [not null, default: 'UTC']
  locale varchar(10) [not null, default: 'pt_BR']
  created_at timestamp
  updated_at timestamp
}

Table company_settings {
  id bigint [pk, increment]
  company_id bigint [not null, ref: > companies.id]
  ai_mode_id bigint [not null, ref: > ai_modes.id]
  allowed_domains json [null, note: 'Array of allowed domains for widget embedding']
  business_hours json [null, note: 'Structured schedule per weekday with open/close times']
  out_of_office_message text [null]
  widget_welcome_message text [null]
  widget_bot_name varchar(255) [null]
  widget_avatar_path varchar(255) [null]
  widget_placeholder_text varchar(255) [null]
  ai_enabled_in_widget boolean [not null, default: true]
  human_handoff_enabled boolean [not null, default: true]
  min_rag_similarity_threshold decimal(3,2) [not null, default: 0.75]
  created_at timestamp
  updated_at timestamp

  indexes {
    company_id [unique]
  }
}

Table users {
  id bigint [pk, increment]
  name varchar(255) [not null]
  email varchar(255) [not null, unique]
  email_verified_at timestamp [null]
  password varchar(255) [not null]
  remember_token varchar(100) [null]
  created_at timestamp
  updated_at timestamp
}

Table company_user {
  id bigint [pk, increment]
  company_id bigint [not null, ref: > companies.id]
  user_id bigint [not null, ref: > users.id]
  role_id bigint [not null, ref: > roles.id]
  is_active boolean [not null, default: true]
  created_at timestamp
  updated_at timestamp

  indexes {
    (company_id, user_id) [unique]
    company_id
    user_id
  }
}

Table user_invitations {
  id bigint [pk, increment]
  company_id bigint [not null, ref: > companies.id]
  invited_by_user_id bigint [not null, ref: > users.id]
  role_id bigint [not null, ref: > roles.id]
  email varchar(255) [not null]
  token varchar(255) [not null, unique]
  accepted_at timestamp [null]
  expires_at timestamp [not null]
  created_at timestamp
  updated_at timestamp

  indexes {
    (company_id, email)
  }
}

Table personal_access_tokens {
  id bigint [pk, increment]
  tokenable_type varchar(255) [not null]
  tokenable_id bigint [not null]
  name varchar(255) [not null]
  token varchar(64) [not null, unique]
  abilities text [null]
  last_used_at timestamp [null]
  expires_at timestamp [null]
  created_at timestamp
  updated_at timestamp

  indexes {
    (tokenable_type, tokenable_id)
  }

  Note: 'Managed by Laravel Sanctum.'
}

Table password_reset_tokens {
  email varchar(255) [pk]
  token varchar(255) [not null]
  created_at timestamp [null]

  Note: 'Managed by Laravel default auth scaffolding.'
}
```

---

## 4. Teams

```dbml
Table teams {
  id bigint [pk, increment]
  company_id bigint [not null, ref: > companies.id]
  name varchar(255) [not null]
  description text [null]
  created_at timestamp
  updated_at timestamp

  indexes {
    (company_id, name) [unique]
    company_id
  }
}

Table team_user {
  id bigint [pk, increment]
  team_id bigint [not null, ref: > teams.id]
  user_id bigint [not null, ref: > users.id]
  created_at timestamp
  updated_at timestamp

  indexes {
    (team_id, user_id) [unique]
  }
}
```

---

## 5. Customers

```dbml
Table customers {
  id bigint [pk, increment]
  company_id bigint [not null, ref: > companies.id]
  name varchar(255) [not null]
  email varchar(255) [null]
  phone varchar(50) [null]
  external_id varchar(255) [null, note: 'Optional ID from the embedding website for identifying returning customers']
  metadata json [null]
  last_seen_at timestamp [null]
  created_at timestamp
  updated_at timestamp

  indexes {
    company_id
    (company_id, email)
    (company_id, external_id)
  }
}

Table customer_notes {
  id bigint [pk, increment]
  company_id bigint [not null, ref: > companies.id]
  customer_id bigint [not null, ref: > customers.id]
  user_id bigint [not null, ref: > users.id]
  content text [not null]
  created_at timestamp
  updated_at timestamp

  indexes {
    (company_id, customer_id)
  }
}

Table tags {
  id bigint [pk, increment]
  company_id bigint [not null, ref: > companies.id]
  name varchar(255) [not null]
  slug varchar(255) [not null]
  created_at timestamp
  updated_at timestamp

  indexes {
    (company_id, slug) [unique]
  }
}

Table customer_tag {
  customer_id bigint [not null, ref: > customers.id]
  tag_id bigint [not null, ref: > tags.id]

  indexes {
    (customer_id, tag_id) [pk]
  }
}
```

---

## 6. Tickets

```dbml
Table tickets {
  id bigint [pk, increment]
  company_id bigint [not null, ref: > companies.id]
  customer_id bigint [not null, ref: > customers.id]
  assigned_user_id bigint [null, ref: > users.id]
  team_id bigint [null, ref: > teams.id]
  ticket_status_id bigint [not null, ref: > ticket_statuses.id]
  ticket_priority_id bigint [not null, ref: > ticket_priorities.id]
  ticket_sentiment_id bigint [null, ref: > ticket_sentiments.id]
  ticket_source_id bigint [not null, ref: > ticket_sources.id]
  protocol_number varchar(255) [not null, unique]
  subject varchar(255) [not null]
  priority_score int [null, note: 'Computed score 0–100 from deterministic rules + AI classification']
  priority_reason text [null, note: 'Human-readable breakdown of score signals shown in UI']
  sentiment_score decimal(4,3) [null]
  sentiment_confidence decimal(4,3) [null]
  sentiment_reason text [null]
  ai_mode_used_id bigint [null, ref: > ai_modes.id]
  human_handoff_requested boolean [not null, default: false]
  first_response_at timestamp [null]
  last_message_at timestamp [null]
  resolved_at timestamp [null]
  closed_at timestamp [null]
  created_at timestamp
  updated_at timestamp

  indexes {
    company_id
    (company_id, ticket_status_id)
    (company_id, ticket_priority_id)
    (company_id, ticket_sentiment_id)
    (company_id, assigned_user_id)
    (company_id, team_id)
    (company_id, last_message_at)
  }
}

Table ticket_tag {
  ticket_id bigint [not null, ref: > tickets.id]
  tag_id bigint [not null, ref: > tags.id]

  indexes {
    (ticket_id, tag_id) [pk]
  }
}

Table ticket_messages {
  id bigint [pk, increment]
  company_id bigint [not null, ref: > companies.id]
  ticket_id bigint [not null, ref: > tickets.id]
  message_type_id bigint [not null, ref: > message_types.id]
  streaming_status_id bigint [null, ref: > streaming_statuses.id]
  sender_type varchar(255) [null, note: 'Polymorphic: App\\Models\\User or App\\Models\\Customer. Null for system messages.']
  sender_id bigint [null]
  content text [not null]
  is_internal boolean [not null, default: false, note: 'True for internal_note type messages']
  is_ai_generated boolean [not null, default: false]
  metadata json [null]
  created_at timestamp
  updated_at timestamp

  indexes {
    (company_id, ticket_id)
    (ticket_id, created_at)
  }

  Note: 'ai_interaction_id is held on ai_interactions via ticket_message_id to avoid a circular FK dependency.'
}

Table ticket_summaries {
  id bigint [pk, increment]
  company_id bigint [not null, ref: > companies.id]
  ticket_id bigint [not null, ref: > tickets.id]
  generated_by_user_id bigint [null, ref: > users.id, note: 'Null when auto-generated']
  problem text [not null]
  context text [null]
  actions_taken text [null]
  current_status text [null]
  sentiment_summary text [null]
  recommended_next_step text [null]
  created_at timestamp
  updated_at timestamp

  indexes {
    (company_id, ticket_id)
  }
}
```

---

## 7. AI Interactions

```dbml
Table ai_interactions {
  id bigint [pk, increment]
  company_id bigint [not null, ref: > companies.id]
  ticket_id bigint [null, ref: > tickets.id]
  ticket_message_id bigint [null, ref: > ticket_messages.id, note: 'Populated when this interaction produced a message']
  user_id bigint [null, ref: > users.id, note: 'Null for automatic background interactions']
  ai_interaction_type_id bigint [not null, ref: > ai_interaction_types.id]
  model varchar(255) [not null, note: 'e.g. gpt-4o-mini, text-embedding-3-small']
  input_tokens int [not null, default: 0]
  output_tokens int [not null, default: 0]
  total_tokens int [not null, default: 0]
  estimated_cost decimal(10,6) [not null, default: 0]
  prompt_version varchar(50) [null]
  success boolean [not null, default: true]
  error_message text [null]
  metadata json [null, note: 'Stores RAG sources used, confidence scores, suggestion outcome (accepted/edited/discarded), etc.']
  created_at timestamp
  updated_at timestamp

  indexes {
    company_id
    (company_id, ai_interaction_type_id)
    (company_id, ticket_id)
    (company_id, created_at)
  }
}
```

---

## 8. Knowledge Base

```dbml
Table knowledge_categories {
  id bigint [pk, increment]
  company_id bigint [not null, ref: > companies.id]
  name varchar(255) [not null]
  slug varchar(255) [not null]
  created_at timestamp
  updated_at timestamp

  indexes {
    (company_id, slug) [unique]
  }
}

Table knowledge_articles {
  id bigint [pk, increment]
  company_id bigint [not null, ref: > companies.id]
  knowledge_category_id bigint [null, ref: > knowledge_categories.id]
  article_status_id bigint [not null, ref: > article_statuses.id]
  knowledge_visibility_id bigint [not null, ref: > knowledge_visibilities.id]
  created_by_user_id bigint [not null, ref: > users.id]
  title varchar(255) [not null]
  content text [not null]
  published_at timestamp [null]
  last_embedded_at timestamp [null, note: 'Timestamp of most recent embedding generation run']
  created_at timestamp
  updated_at timestamp

  indexes {
    company_id
    (company_id, article_status_id)
    (company_id, knowledge_visibility_id)
  }
}

Table knowledge_documents {
  id bigint [pk, increment]
  company_id bigint [not null, ref: > companies.id]
  document_status_id bigint [not null, ref: > document_statuses.id]
  knowledge_visibility_id bigint [not null, ref: > knowledge_visibilities.id]
  uploaded_by_user_id bigint [not null, ref: > users.id]
  title varchar(255) [not null]
  document_path varchar(255) [not null]
  mime_type varchar(100) [not null]
  file_size_bytes bigint [not null]
  processing_error text [null]
  processed_at timestamp [null]
  last_embedded_at timestamp [null]
  created_at timestamp
  updated_at timestamp

  indexes {
    company_id
    (company_id, document_status_id)
  }
}

Table knowledge_chunks {
  id bigint [pk, increment]
  company_id bigint [not null, ref: > companies.id]
  knowledge_source_type_id bigint [not null, ref: > knowledge_source_types.id]
  knowledge_visibility_id bigint [not null, ref: > knowledge_visibilities.id]
  source_id bigint [not null, note: 'Polymorphic ID — refers to knowledge_articles.id, knowledge_documents.id, or tickets.id depending on source_type']
  title varchar(255) [null]
  content text [not null]
  chunk_index int [not null]
  token_count int [not null]
  embedding "vector(1536)" [null, note: 'pgvector column. Dimension matches text-embedding-3-small. Null until embedding job completes.']
  metadata json [null]
  created_at timestamp
  updated_at timestamp

  indexes {
    company_id
    (company_id, knowledge_source_type_id, source_id)
    (company_id, knowledge_visibility_id)
  }

  Note: 'Add a pgvector IVFFlat or HNSW index on the embedding column after initial data load: CREATE INDEX ON knowledge_chunks USING hnsw (embedding vector_cosine_ops) WHERE company_id = ?'
}
```

---

## 9. Usage & Subscriptions

```dbml
Table subscriptions {
  id bigint [pk, increment]
  company_id bigint [not null, ref: > companies.id]
  plan_id bigint [not null, ref: > plans.id]
  started_at timestamp [not null]
  ends_at timestamp [null, note: 'Null = active indefinitely (common in simulated billing)']
  is_active boolean [not null, default: true]
  created_at timestamp
  updated_at timestamp

  indexes {
    company_id
  }
}

Table usage_records {
  id bigint [pk, increment]
  company_id bigint [not null, ref: > companies.id]
  usage_metric_type_id bigint [not null, ref: > usage_metric_types.id]
  quantity bigint [not null, default: 0]
  period_start date [not null]
  period_end date [not null]
  metadata json [null]
  created_at timestamp
  updated_at timestamp

  indexes {
    (company_id, usage_metric_type_id, period_start) [unique]
    company_id
  }

  Note: 'One row per company per metric per billing period. Incremented via UpdateCompanyUsageJob.'
}
```

---

## 10. Infrastructure Tables

> These tables are created by Laravel core, Sanctum, or Horizon migrations. They are listed for reference only.

```dbml
Table jobs {
  id bigint [pk, increment]
  queue varchar(255) [not null]
  payload longtext [not null]
  attempts tinyint [not null]
  reserved_at int [null]
  available_at int [not null]
  created_at int [not null]

  indexes {
    queue
  }
}

Table failed_jobs {
  id bigint [pk, increment]
  uuid varchar(255) [not null, unique]
  connection text [not null]
  queue text [not null]
  payload longtext [not null]
  exception longtext [not null]
  failed_at timestamp [not null, default: `now()`]
}

Table job_batches {
  id varchar(255) [pk]
  name varchar(255) [not null]
  total_jobs int [not null]
  pending_jobs int [not null]
  failed_jobs int [not null]
  failed_job_ids longtext [not null]
  options mediumtext [null]
  cancelled_at int [null]
  created_at int [not null]
  finished_at int [null]
}

Table cache {
  key varchar(255) [pk]
  value mediumtext [not null]
  expiration int [not null]
}

Table cache_locks {
  key varchar(255) [pk]
  owner varchar(255) [not null]
  expiration int [not null]
}
```

---

## Relationship Summary

```dbml
// Plans → Companies
Ref: companies.plan_id > plans.id

// Companies → all tenant-scoped tables (representative sample)
Ref: company_settings.company_id > companies.id
Ref: company_user.company_id > companies.id
Ref: teams.company_id > companies.id
Ref: customers.company_id > companies.id
Ref: tickets.company_id > companies.id
Ref: ticket_messages.company_id > companies.id
Ref: knowledge_articles.company_id > companies.id
Ref: knowledge_chunks.company_id > companies.id
Ref: ai_interactions.company_id > companies.id
Ref: usage_records.company_id > companies.id

// Tickets
Ref: tickets.customer_id > customers.id
Ref: tickets.assigned_user_id > users.id
Ref: tickets.team_id > teams.id
Ref: tickets.ticket_status_id > ticket_statuses.id
Ref: tickets.ticket_priority_id > ticket_priorities.id
Ref: tickets.ticket_sentiment_id > ticket_sentiments.id
Ref: tickets.ticket_source_id > ticket_sources.id
Ref: tickets.ai_mode_used_id > ai_modes.id

// Messages
Ref: ticket_messages.ticket_id > tickets.id
Ref: ticket_messages.message_type_id > message_types.id
Ref: ticket_messages.streaming_status_id > streaming_statuses.id

// AI
Ref: ai_interactions.ticket_id > tickets.id
Ref: ai_interactions.ticket_message_id > ticket_messages.id
Ref: ai_interactions.user_id > users.id
Ref: ai_interactions.ai_interaction_type_id > ai_interaction_types.id

// Knowledge
Ref: knowledge_articles.knowledge_category_id > knowledge_categories.id
Ref: knowledge_articles.article_status_id > article_statuses.id
Ref: knowledge_articles.knowledge_visibility_id > knowledge_visibilities.id
Ref: knowledge_documents.document_status_id > document_statuses.id
Ref: knowledge_documents.knowledge_visibility_id > knowledge_visibilities.id
Ref: knowledge_chunks.knowledge_source_type_id > knowledge_source_types.id
Ref: knowledge_chunks.knowledge_visibility_id > knowledge_visibilities.id

// Usage
Ref: subscriptions.company_id > companies.id
Ref: subscriptions.plan_id > plans.id
Ref: usage_records.usage_metric_type_id > usage_metric_types.id
```
