package com.acme.shop.model;

import java.math.BigDecimal;

public class Product implements Entity<Long>, Comparable<Product> {
    private final Long id;
    private String name;
    protected BigDecimal price;
    Category category;
    public static final int MAX_NAME = 120;

    public Product(Long id, String name) {
        this.id = id;
        this.name = name;
    }

    @Override
    public Long id() { return id; }

    public int compareTo(Product other) { return name.compareTo(other.name); }

    public enum Category { FOOD, TOOLS }
}
