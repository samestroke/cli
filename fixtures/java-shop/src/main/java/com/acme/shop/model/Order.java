package com.acme.shop.model;

import java.util.List;
import java.util.Map;

public abstract class Order implements Entity<Long> {
    private Long id;
    private List<Line> lines;
    private Map<Product, @Deprecated Integer> stock;
    private Status status;

    public abstract java.math.BigDecimal total(Product.Category... categories);

    public record Line(Product product, int quantity) {}

    public enum Status implements com.acme.shop.model.Labelled {
        OPEN, PAID;
        public String label() { return name().toLowerCase(); }
    }
}
