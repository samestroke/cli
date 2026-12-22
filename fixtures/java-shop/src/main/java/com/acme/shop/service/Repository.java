package com.acme.shop.service;

import com.acme.shop.model.Entity;
import java.util.Optional;

public interface Repository<T extends Entity<ID>, ID> {
    Optional<T> find(ID id);
    void save(T entity);
    default int count() { return 0; }
}
