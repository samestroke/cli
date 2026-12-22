package com.acme.shop.model;

/** Anything with an identity. */
public interface Entity<ID> {
    ID id();
}
