package com.childishforces.oxide.companion.model

import com.childishforces.oxide.companion.core.Field
import com.childishforces.oxide.companion.core.FieldAnswer
import com.childishforces.oxide.companion.core.FieldKind

/**
 * What's been filled in of a question's form so far. The model keeps it
 * (`AppModel.drafts`): a row's own state goes when it scrolls away.
 */
data class QuestionDraft(
    /** The options picked, by field. */
    val picked: Map<String, Set<String>> = emptyMap(),
    /** The fields whose "Other" is picked. */
    val other: Set<String> = emptySet(),
    /** What's typed, by field: a text field's, or "Other"'s. */
    val texts: Map<String, String> = emptyMap(),
    /** The question shown, by position. */
    val step: Int = 0,
) {
    private fun text(field: Field) = texts[field.id].orEmpty().trim()

    fun picked(field: Field): Set<String> = picked[field.id].orEmpty()

    /** Picks (or unpicks) an option: one's alone unless several may be. */
    fun toggle(option: String, field: Field, multiple: Boolean): QuestionDraft {
        if (!multiple) return copy(picked = picked + (field.id to setOf(option)), other = other - field.id)
        val now = picked(field)
        return copy(picked = picked + (field.id to if (option in now) now - option else now + option))
    }

    fun toggleOther(field: Field, multiple: Boolean): QuestionDraft = when {
        !multiple -> copy(picked = picked + (field.id to emptySet()), other = other + field.id)
        field.id in other -> copy(other = other - field.id)
        else -> copy(other = other + field.id)
    }

    fun typed(field: Field, text: String) = copy(texts = texts + (field.id to text))

    /**
     * Whether [field] has an answer the Mac will take: no "Other" left empty,
     * a number where one's wanted.
     */
    fun answers(field: Field): Boolean = when (val kind = field.kind) {
        is FieldKind.Text -> text(field).let { it.isNotEmpty() && (!kind.number || it.toDoubleOrNull() != null) }
        is FieldKind.Choice -> if (field.id in other) text(field).isNotEmpty() else picked(field).isNotEmpty()
    }

    fun answer(field: Field): FieldAnswer = when (val kind = field.kind) {
        is FieldKind.Text -> FieldAnswer(field.id, listOf(text(field)))
        // In the order the Mac listed them, then your own.
        is FieldKind.Choice -> FieldAnswer(
            field.id,
            kind.options.map { it.label }.filter { it in picked(field) } +
                if (field.id in other) listOf(text(field)) else emptyList())
    }
}
